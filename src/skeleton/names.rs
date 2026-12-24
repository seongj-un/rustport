//! Rust names for TypeScript names: `snake_case` for functions, fields and
//! modules, `PascalCase` for types and variants, `SCREAMING_CASE` for
//! constants, with Rust keywords escaped.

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
/// files have such names, and the checks refuse them by name.
pub fn value(name: String) -> String {
    if name == "process" || name == "fs" || name.starts_with("rt_") {
        format!("{name}_")
    } else {
        name
    }
}

/// Makes an identifier start with a letter or `_`.
fn leading(ident: String, prefix: &str) -> String {
    match ident.chars().next() {
        None => prefix.to_string(),
        Some(c) if c.is_ascii_digit() => format!("{prefix}{ident}"),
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
/// (E0754, issue #213), so other letters are left out: `2024년/결산_v2`
/// gives `n2024_v2`, and a path without an ASCII letter or digit `module`.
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

/// The name without a `r#` prefix or `_` keyword suffix, for display.
pub fn bare(ident: &str) -> &str {
    ident.strip_prefix("r#").unwrap_or(ident)
}

/// Gives `name`, or `name2`, `name3` ... until `taken` says it is free.
pub fn unique(name: String, taken: impl Fn(&str) -> bool) -> String {
    if !taken(&name) {
        return name;
    }
    (2..)
        .map(|n| format!("{name}{n}"))
        .find(|candidate| !taken(candidate))
        .expect("an unused name")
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
        assert_eq!(unique("a".into(), |n| n == "a" || n == "a2"), "a3");
        assert_eq!(value(snake("process")), "process_");
        assert_eq!(value(snake("processLine")), "process_line");
        assert_eq!(value(snake("type")), "r#type");
    }
}
