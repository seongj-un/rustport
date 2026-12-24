//! Compiled Python patterns the rules translated (issue #182): those with
//! a `$` that is not MULTILINE where `py::re` is not enough. Each is a
//! `static` of its module (`LINE_RE.match_(text)` is Python's
//! `LINE_RE.match(text)`, and `re.match(pattern, text)` where the pattern
//! was written in the call); its methods give Python's own matches, groups
//! and positions, so do not write such a pattern again with the regex
//! crate. Positions count code points, as in Python.

use std::rc::Rc;
use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::{Captures, Regex, RegexBuilder};

/// Stands for every newline of the text but a final one while a pattern
/// runs on it: `(?m:$)` then matches at the end of the text and before that
/// final newline and nowhere else. One byte, as the newline is.
const INNER_NEWLINE: char = '\0';

/// A pattern `re.compile` made, translated by the rules.
#[derive(Debug)]
pub struct Pattern {
    rust: &'static str,
    names: &'static [(&'static str, usize)],
    repeats: bool,
    anywhere: OnceLock<Regex>,
    at_start: OnceLock<Regex>,
    whole: OnceLock<Regex>,
}

/// Python's match object.
#[derive(Debug, Clone)]
pub struct Match {
    text: Rc<str>,
    /// Byte positions of group 0 and the others, `None` for a group that
    /// took no part.
    spans: Vec<Option<(usize, usize)>>,
    names: &'static [(&'static str, usize)],
}

/// Stops the program where Python's result is not known here.
fn outside(what: &str) -> ! {
    panic!("{what} is outside rustport v1")
}

impl Pattern {
    /// For the rules only: the translated pattern, its group names, and
    /// whether it may be looked for again and again (`findall`, `sub` ..).
    pub const fn translated(
        rust: &'static str,
        names: &'static [(&'static str, usize)],
        repeats: bool,
    ) -> Pattern {
        Pattern {
            rust,
            names,
            repeats,
            anywhere: OnceLock::new(),
            at_start: OnceLock::new(),
            whole: OnceLock::new(),
        }
    }

    /// `p.search(text)`: the first match anywhere.
    pub fn search(&self, text: &str) -> Option<Match> {
        self.first(&self.anywhere, "", "", text)
    }

    /// `p.match(text)`: a match at the start of the text.
    pub fn match_(&self, text: &str) -> Option<Match> {
        self.first(&self.at_start, r"\A(?:", ")", text)
    }

    /// `p.fullmatch(text)`: a match of the whole text.
    pub fn fullmatch(&self, text: &str) -> Option<Match> {
        self.first(&self.whole, r"\A(?:", r")\z", text)
    }

    /// `p.finditer(text)`, `[m for m in p.finditer(text)]`.
    pub fn finditer(&self, text: &str) -> Vec<Match> {
        self.each(text, usize::MAX)
    }

    /// `p.findall(text)` of a pattern with no group (the matches) or one
    /// (that group's texts, "" where it took no part).
    pub fn findall(&self, text: &str) -> Vec<String> {
        self.each(text, usize::MAX)
            .iter()
            .map(|m| match m.spans.len() {
                1 | 2 => m.group(m.spans.len() - 1).unwrap_or("").to_string(),
                _ => outside("findall of a pattern with several groups (use findall_groups)"),
            })
            .collect()
    }

    /// `p.findall(text)` of a pattern with two groups or more: the groups'
    /// texts per match, "" for one that took no part.
    pub fn findall_groups(&self, text: &str) -> Vec<Vec<String>> {
        self.each(text, usize::MAX)
            .iter()
            .map(|m| {
                (1..m.spans.len())
                    .map(|i| m.group(i).unwrap_or("").to_string())
                    .collect()
            })
            .collect()
    }

    /// `p.split(text, maxsplit)`; 0 splits everywhere. The texts of the
    /// pattern's groups are in the list too, as in Python; one that took no
    /// part (Python's `None`) stops the program.
    pub fn split(&self, text: &str, maxsplit: i64) -> Vec<String> {
        let mut out = Vec::new();
        let mut last = 0;
        for m in self.each(text, limit(maxsplit)) {
            let (start, end) = m.bytes(0);
            out.push(text[last..start].to_string());
            for i in 1..m.spans.len() {
                match m.group(i) {
                    Some(group) => out.push(group.to_string()),
                    None => outside("split at a match with a group that took no part"),
                }
            }
            last = end;
        }
        out.push(text[last..].to_string());
        out
    }

    /// `p.sub(repl, text, count)`; count 0 replaces every match. `repl` is
    /// Python's template: `\1`, `\g<name>` and `\n` are read in it.
    pub fn sub(&self, repl: &str, text: &str, count: i64) -> String {
        self.subn(repl, text, count).0
    }

    /// `p.subn(repl, text, count)`: the text and how many were replaced.
    pub fn subn(&self, repl: &str, text: &str, count: i64) -> (String, i64) {
        let found = self.each(text, limit(count));
        let parts = self.template(repl);
        (
            replaced(text, &found, |m| m.filled(&parts)),
            found.len() as i64,
        )
    }

    /// `p.sub(function, text, count)`.
    pub fn sub_with(
        &self,
        mut repl: impl FnMut(&Match) -> String,
        text: &str,
        count: i64,
    ) -> String {
        replaced(text, &self.each(text, limit(count)), |m| repl(m))
    }

    /// `p.sub(function, text, count)` of a function that can raise.
    pub fn try_sub_with<E>(
        &self,
        mut repl: impl FnMut(&Match) -> Result<String, E>,
        text: &str,
        count: i64,
    ) -> Result<String, E> {
        let mut failed = None;
        let out = replaced(text, &self.each(text, limit(count)), |m| {
            if failed.is_some() {
                return String::new();
            }
            repl(m).unwrap_or_else(|e| {
                failed = Some(e);
                String::new()
            })
        });
        match failed {
            Some(e) => Err(e),
            None => Ok(out),
        }
    }

    fn first(
        &self,
        kept: &OnceLock<Regex>,
        before: &str,
        after: &str,
        text: &str,
    ) -> Option<Match> {
        let marked = self.marked(text);
        let found = self.regex(kept, before, after).captures(&marked)?;
        Some(self.found(&Rc::from(text), &found))
    }

    /// Python's matches one after another, at most `most` of them. An empty
    /// match may follow another match directly; after an empty one the next
    /// is a longer one at the same place, which these patterns never have
    /// (the frontend's `carried_regex`), or one further on.
    fn each(&self, text: &str, most: usize) -> Vec<Match> {
        if !self.repeats {
            outside(
                "looking again and again for a pattern that may match no text before it tries a longer one",
            );
        }
        let marked = self.marked(text);
        let shared: Rc<str> = Rc::from(text);
        let regex = self.regex(&self.anywhere, "", "");
        let mut out = Vec::new();
        let (mut from, mut after_empty) = (0, false);
        while out.len() < most {
            let Some(found) = regex.captures_at(&marked, from) else {
                break;
            };
            let m = self.found(&shared, &found);
            let (start, end) = m.bytes(0);
            if after_empty && start == end && start == from {
                match marked[from..].chars().next() {
                    Some(c) => from += c.len_utf8(),
                    None => break,
                }
                after_empty = false;
                continue;
            }
            after_empty = start == end;
            from = end;
            out.push(m);
        }
        out
    }

    fn found(&self, text: &Rc<str>, found: &Captures) -> Match {
        Match {
            text: text.clone(),
            spans: found
                .iter()
                .map(|g| g.map(|g| (g.start(), g.end())))
                .collect(),
            names: self.names,
        }
    }

    fn regex<'a>(&self, kept: &'a OnceLock<Regex>, before: &str, after: &str) -> &'a Regex {
        kept.get_or_init(|| {
            RegexBuilder::new(&format!("{before}{}{after}", self.rust))
                .size_limit(1 << 28)
                .build()
                .unwrap_or_else(|e| outside(&format!("a pattern the regex crate refuses ({e})")))
        })
    }

    /// The text with every newline but a final one changed into
    /// [`INNER_NEWLINE`].
    fn marked(&self, text: &str) -> String {
        if text.contains(INNER_NEWLINE) {
            outside("a text with a NUL character under a pattern with `$`");
        }
        // Python's `\b` goes by `str.isalnum` and `_`, the regex crate's by
        // Unicode's word characters. The rules write a backslash of the
        // pattern as `\x{5c}`, so `\b` is always the boundary.
        // `(?-u:\b)` is that of re.ASCII, the same in both.
        if !text.is_ascii() && self.rust.replace(r"(?-u:\b)", "").contains(r"\b") {
            static OTHER_WORD: OnceLock<Regex> = OnceLock::new();
            let other = OTHER_WORD
                .get_or_init(|| Regex::new(r"[\w~~[\p{L}\p{N}_]]").expect("a fixed pattern"));
            if other.is_match(text) {
                outside(
                    r"a text with a combining mark or a like character under a pattern with `\b`",
                );
            }
        }
        match text.strip_suffix('\n') {
            Some(body) => body.replace('\n', "\0") + "\n",
            None => text.replace('\n', "\0"),
        }
    }

    /// The parts of a replacement template, as `re` reads one.
    fn template(&self, repl: &str) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut rest = repl.chars().peekable();
        let group = |parts: &mut Vec<Part>, literal: &mut String, i: usize| {
            if i >= self.regex(&self.anywhere, "", "").captures_len() {
                outside("a replacement that names a group the pattern does not have");
            }
            parts.push(Part::Text(std::mem::take(literal)));
            parts.push(Part::Group(i));
        };
        while let Some(c) = rest.next() {
            if c != '\\' {
                literal.push(c);
                continue;
            }
            match rest.next() {
                Some('g') => {
                    let after: String = rest.clone().collect();
                    let name = after
                        .strip_prefix('<')
                        .and_then(|name| name.split_once('>'))
                        .map_or("", |(name, _)| name);
                    // The name and its `<` and `>`.
                    rest.nth(name.chars().count() + 1);
                    let number = match self.names.iter().find(|(n, _)| *n == name) {
                        Some((_, i)) => Some(*i),
                        None if name.chars().all(|c| c.is_ascii_digit()) => name.parse().ok(),
                        None => None,
                    };
                    match number {
                        Some(i) => group(&mut parts, &mut literal, i),
                        None => {
                            outside("a replacement that names a group the pattern does not have")
                        }
                    }
                }
                Some(first @ '1'..='9') => {
                    let mut number = first.to_digit(10).unwrap_or(0);
                    if let Some(second) = rest.peek().and_then(|c| c.to_digit(10)) {
                        rest.next();
                        number = number * 10 + second;
                        if rest.peek().is_some_and(|c| c.is_digit(8)) && first < '8' && second < 8 {
                            outside("a character given in octal in a replacement");
                        }
                    }
                    group(&mut parts, &mut literal, number as usize);
                }
                Some('n') => literal.push('\n'),
                Some('t') => literal.push('\t'),
                Some('r') => literal.push('\r'),
                Some('\\') => literal.push('\\'),
                Some(c) if !c.is_ascii_alphanumeric() => {
                    literal.push('\\');
                    literal.push(c);
                }
                _ => outside(
                    "an escape other than \\1, \\g<name>, \\n, \\t, \\r and \\\\ in a replacement",
                ),
            }
        }
        parts.push(Part::Text(literal));
        parts
    }
}

/// A part of a replacement template.
enum Part {
    Text(String),
    Group(usize),
}

/// Python's `count` and `maxsplit`: 0 is every match, a negative one none.
fn limit(count: i64) -> usize {
    match count {
        0 => usize::MAX,
        n => usize::try_from(n).unwrap_or(0),
    }
}

/// `text` with each match changed into what `repl` gives for it.
fn replaced(text: &str, found: &[Match], mut repl: impl FnMut(&Match) -> String) -> String {
    let mut out = String::new();
    let mut last = 0;
    for m in found {
        let (start, end) = m.bytes(0);
        out.push_str(&text[last..start]);
        out.push_str(&repl(m));
        last = end;
    }
    out.push_str(&text[last..]);
    out
}

impl Match {
    /// `m.group(i)`, `m[i]`; `m.group()` is `group(0)`. `None` for a group
    /// that took no part.
    pub fn group(&self, i: usize) -> Option<&str> {
        self.at(i).map(|(start, end)| &self.text[start..end])
    }

    /// `m.group("name")`, `m["name"]`.
    pub fn group_named(&self, name: &str) -> Option<&str> {
        self.group(self.number(name))
    }

    /// `m.groups()`: every group from 1 on.
    pub fn groups(&self) -> Vec<Option<String>> {
        (1..self.spans.len())
            .map(|i| self.group(i).map(str::to_string))
            .collect()
    }

    /// `m.groupdict()`.
    pub fn groupdict(&self) -> IndexMap<String, Option<String>> {
        self.names
            .iter()
            .map(|(name, i)| (name.to_string(), self.group(*i).map(str::to_string)))
            .collect()
    }

    /// `m.start(i)`, -1 for a group that took no part.
    pub fn start(&self, i: usize) -> i64 {
        self.span(i).0
    }

    /// `m.end(i)`, -1 for a group that took no part.
    pub fn end(&self, i: usize) -> i64 {
        self.span(i).1
    }

    /// `m.span(i)`, `(-1, -1)` for a group that took no part.
    pub fn span(&self, i: usize) -> (i64, i64) {
        let points = |to: usize| self.text[..to].chars().count() as i64;
        self.at(i)
            .map_or((-1, -1), |(start, end)| (points(start), points(end)))
    }

    /// The number of the group `name`, for `m.start("name")` and the like.
    pub fn number(&self, name: &str) -> usize {
        match self.names.iter().find(|(n, _)| *n == name) {
            Some((_, i)) => *i,
            None => outside("a group the pattern does not have"),
        }
    }

    /// `m.string`.
    pub fn string(&self) -> &str {
        &self.text
    }

    fn at(&self, i: usize) -> Option<(usize, usize)> {
        match self.spans.get(i) {
            Some(span) => *span,
            None => outside("a group the pattern does not have"),
        }
    }

    /// The bytes of a group known to be there (group 0).
    fn bytes(&self, i: usize) -> (usize, usize) {
        self.at(i).unwrap_or((0, 0))
    }

    fn filled(&self, parts: &[Part]) -> String {
        parts
            .iter()
            .map(|part| match part {
                Part::Text(text) => text.as_str(),
                Part::Group(i) => self.group(*i).unwrap_or(""),
            })
            .collect()
    }
}
