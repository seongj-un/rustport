//! Python's `re.search` and `re.match` for a pattern with a `$` that is
//! not MULTILINE (issue #57). Python's `$` matches at the end of the text
//! and also before one final newline; the regex crate's `\z` only at the
//! end. Write such a `$` as `\z` in the pattern and call these instead of
//! the regex crate's own methods: they run the pattern on the text and,
//! when the text ends with a newline, on the text without it, and keep the
//! match that starts first (the one on the whole text when both start at
//! the same place). For the patterns rustport lets through (a `$` at the
//! end, `docs/convert-python.md`) that is Python's match with the same
//! span and group spans. Not for other patterns: a Python `\Z` is `\z`
//! with the regex crate's own methods, and `re.fullmatch` is
//! `^(?:...)\z`.

use regex::{Captures, Regex};

/// `re.search(pattern, text)` or `compiled.search(text)` of a pattern
/// whose `$` (not MULTILINE) is written as `\z`.
pub fn search<'t>(re: &Regex, text: &'t str) -> Option<Captures<'t>> {
    first(
        re.captures(text),
        text.strip_suffix('\n').and_then(|t| re.captures(t)),
    )
}

/// `re.match(pattern, text)` or `compiled.match(text)` (a match at the
/// start of the text) of a pattern whose `$` (not MULTILINE) is written
/// as `\z`.
pub fn match_<'t>(re: &Regex, text: &'t str) -> Option<Captures<'t>> {
    // The leftmost match starts at 0 when one does, with the same groups.
    let at_start = |c: Option<Captures<'t>>| c.filter(|c| c.get(0).is_some_and(|m| m.start() == 0));
    first(
        at_start(re.captures(text)),
        text.strip_suffix('\n')
            .and_then(|t| at_start(re.captures(t))),
    )
}

/// The match that starts first; the whole text's on a tie.
fn first<'t>(whole: Option<Captures<'t>>, cut: Option<Captures<'t>>) -> Option<Captures<'t>> {
    match (whole, cut) {
        (Some(w), Some(c)) => {
            let start = |m: &Captures<'t>| m.get(0).map_or(0, |m| m.start());
            if start(&c) < start(&w) {
                Some(c)
            } else {
                Some(w)
            }
        }
        (w, c) => w.or(c),
    }
}
