//! `java.lang.String`.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use super::exceptions::out_of_memory;
use super::stream_sources::in_turn;
use super::{Array, IntStream, Stream, Throwable, character, tables};

/// A Java `String`: a sequence of UTF-16 units (`char`), which may hold an
/// unpaired surrogate. Copies share the text. `==`, `<` and `Hash` are those
/// of `equals` and `compareTo`.
///
/// A Rust `String` cannot hold an unpaired surrogate, and Java programs
/// make them all the time without showing them: `for (char c :
/// s.toCharArray()) r += c` holds half of an emoji after every other step.
/// So the units themselves are kept: as one byte each while all of them are
/// ASCII, else as `u16`. With both, `charAt` and `length` take no longer for
/// a long string than for a short one.
///
/// Methods that take a string take a `&str`, a `JString` or a reference to
/// one. An index is an `int`, in units.
#[derive(Clone)]
pub struct JString(Repr);

#[derive(Clone)]
enum Repr {
    /// Only ASCII.
    Ascii(Rc<str>),
    /// At least one unit that is not ASCII.
    Wide(Rc<[u16]>),
}

/// `StringIndexOutOfBoundsException: Index 5 out of bounds for length 3`.
pub(super) fn bad_index(index: i32, length: usize) -> Throwable {
    Throwable::new(
        "java.lang.StringIndexOutOfBoundsException",
        format!("Index {index} out of bounds for length {length}"),
    )
}

/// The units from `begin` up to `end`, or `StringIndexOutOfBoundsException:
/// Range [2, 1) out of bounds for length 3`.
pub(super) fn range(
    begin: i32,
    end: i32,
    length: usize,
) -> Result<std::ops::Range<usize>, Throwable> {
    if 0 <= begin && begin <= end && end as usize <= length {
        return Ok(begin as usize..end as usize);
    }
    Err(Throwable::new(
        "java.lang.StringIndexOutOfBoundsException",
        format!("Range [{begin}, {end}) out of bounds for length {length}"),
    ))
}

/// Where `what` first is in `units` at `from` or later.
pub(super) fn find<U: PartialEq>(units: &[U], what: &[U], from: usize) -> Option<usize> {
    let rest = units.get(from..)?;
    let at = match what {
        [] => Some(0),
        [unit] => rest.iter().position(|u| u == unit),
        _ => rest.windows(what.len()).position(|w| w == what),
    };
    at.map(|i| from + i)
}

/// Where `what` last is in `units` at `from` or earlier.
pub(super) fn find_last<U: PartialEq>(units: &[U], what: &[U], from: usize) -> Option<usize> {
    let last = units.len().checked_sub(what.len())?.min(from);
    (0..=last).rev().find(|i| units[*i..].starts_with(what))
}

/// The units as bytes when all are ASCII, as those of an ASCII string are.
fn ascii(units: &[u16]) -> Option<Vec<u8>> {
    let byte = |u: &u16| u8::try_from(*u).ok().filter(u8::is_ascii);
    units.iter().map(byte).collect()
}

/// -1 for `None`, as `indexOf` gives it.
pub(super) fn index_or_minus_one(at: Option<usize>) -> i32 {
    at.map_or(-1, |i| i as i32)
}

/// Adds the one or two units of `code`.
fn push_code_point(units: &mut Vec<u16>, code: i32) {
    // Every caller has a code point.
    units.extend(character::units_of(code).unwrap_or_default());
}

/// The code point that the unit at `i` is, or is half of, and where its last
/// unit is.
fn code_point_with(units: &[u16], i: usize) -> (i32, usize) {
    let pair = |i: usize| match units.get(i..i + 2) {
        Some([a, b]) if character::is_surrogate_pair(*a, *b) => {
            Some((character::to_code_point(*a, *b), i + 1))
        }
        _ => None,
    };
    pair(i)
        .or_else(|| i.checked_sub(1).and_then(pair))
        .unwrap_or((units[i].into(), i))
}

#[cfg(test)]
thread_local! {
    /// How often this thread copied a string to look at its units.
    pub static COPIES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl JString {
    /// The string with this text.
    pub fn new(text: &str) -> JString {
        if text.is_ascii() {
            JString(Repr::Ascii(text.into()))
        } else {
            JString(Repr::Wide(text.encode_utf16().collect()))
        }
    }

    /// `new String(chars)`, `String.valueOf(chars)`.
    pub fn from_char_array(chars: &Array<u16>) -> JString {
        chars.with(|units| JString::from_units(units))
    }

    /// The string with these units.
    pub fn from_units(units: &[u16]) -> JString {
        if units.iter().all(|u| *u < 0x80) {
            let text: String = units.iter().map(|u| char::from(*u as u8)).collect();
            JString(Repr::Ascii(text.into()))
        } else {
            JString(Repr::Wide(units.into()))
        }
    }

    /// The text, when every unit is ASCII.
    pub(super) fn ascii(&self) -> Option<&str> {
        match &self.0 {
            Repr::Ascii(s) => Some(s),
            Repr::Wide(_) => None,
        }
    }

    pub(super) fn units(&self) -> Cow<'_, [u16]> {
        #[cfg(test)]
        if let Repr::Ascii(_) = self.0 {
            COPIES.set(COPIES.get() + 1);
        }
        match &self.0 {
            Repr::Ascii(s) => s.bytes().map(u16::from).collect(),
            Repr::Wide(units) => Cow::Borrowed(units),
        }
    }

    fn len(&self) -> usize {
        match &self.0 {
            Repr::Ascii(s) => s.len(),
            Repr::Wide(units) => units.len(),
        }
    }

    fn unit(&self, i: usize) -> Option<u16> {
        match &self.0 {
            Repr::Ascii(s) => s.as_bytes().get(i).map(|b| u16::from(*b)),
            Repr::Wide(units) => units.get(i).copied(),
        }
    }

    fn slice(&self, range: std::ops::Range<usize>) -> JString {
        match &self.0 {
            Repr::Ascii(s) => JString(Repr::Ascii(s[range].into())),
            Repr::Wide(units) => JString::from_units(&units[range]),
        }
    }

    /// `s.toCharArray()`.
    pub fn to_char_array(&self) -> Array<u16> {
        self.to_units().into()
    }

    pub(super) fn to_units(&self) -> Vec<u16> {
        self.units().into_owned()
    }

    /// `s.length()`: UTF-16 units, so 2 for an emoji.
    pub fn length(&self) -> i32 {
        self.len() as i32
    }

    /// `s.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `s.isBlank()`: empty, or only `Character.isWhitespace`.
    pub fn is_blank(&self) -> bool {
        self.points().all(character::is_whitespace)
    }

    /// `s.charAt(index)`.
    pub fn char_at(&self, index: i32) -> Result<u16, Throwable> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.unit(i))
            .ok_or_else(|| bad_index(index, self.len()))
    }

    /// `s.codePointAt(index)`.
    pub fn code_point_at(&self, index: i32) -> Result<i32, Throwable> {
        let first = self.char_at(index)?;
        Ok(match self.unit(index as usize + 1) {
            Some(next) if character::is_surrogate_pair(first, next) => {
                character::to_code_point(first, next)
            }
            _ => first.into(),
        })
    }

    fn each_unit(&self) -> impl Iterator<Item = u16> + use<> {
        let text = self.clone();
        (0..self.len()).map_while(move |i| text.unit(i))
    }

    /// The code points; an unpaired surrogate is one of its own.
    pub(super) fn points(&self) -> impl Iterator<Item = i32> + use<> {
        char::decode_utf16(self.each_unit()).map(|c| match c {
            Ok(c) => c as i32,
            Err(e) => e.unpaired_surrogate().into(),
        })
    }

    /// `s.chars()`: the units as `int`s. `s.chars().filter(|c| Ok(c ==
    /// 'a' as i32)).count()?`.
    pub fn chars(&self) -> IntStream<'static> {
        let units = self.each_unit().map(i32::from);
        IntStream(in_turn(units, Some(self.length())))
    }

    /// `s.codePoints()`; an unpaired surrogate is one of its own.
    pub fn code_points(&self) -> IntStream<'static> {
        let is_latin_1 = match &self.0 {
            Repr::Ascii(_) => true,
            Repr::Wide(units) => units.iter().all(|c| *c < 0x100),
        };
        match is_latin_1 {
            true => self.chars(),
            // The JDK does not count the pairs before it runs.
            false => IntStream(in_turn(self.points(), None)),
        }
    }

    /// `s.substring(begin)`.
    pub fn substring_from(&self, begin: i32) -> Result<JString, Throwable> {
        self.substring(begin, self.length())
    }

    /// `s.substring(begin, end)`.
    pub fn substring(&self, begin: i32, end: i32) -> Result<JString, Throwable> {
        Ok(self.slice(range(begin, end, self.len())?))
    }

    /// `s.indexOf(what)` for a string, a `char` or a code point: -1 when it
    /// is not there.
    pub fn index_of(&self, what: impl Needle) -> i32 {
        self.index_of_from(what, 0)
    }

    /// `s.indexOf(what, from)`.
    pub fn index_of_from(&self, what: impl Needle, from: i32) -> i32 {
        let from = (from.max(0) as usize).min(self.len());
        let found = what.needle().and_then(|what| match &self.0 {
            Repr::Ascii(s) => find(s.as_bytes(), &ascii(&what)?, from),
            Repr::Wide(units) => find(units, &what, from),
        });
        index_or_minus_one(found)
    }

    /// `s.lastIndexOf(what)`.
    pub fn last_index_of(&self, what: impl Needle) -> i32 {
        self.last_index_of_from(what, i32::MAX)
    }

    /// `s.lastIndexOf(what, from)`: at `from` or earlier.
    pub fn last_index_of_from(&self, what: impl Needle, from: i32) -> i32 {
        let from = usize::try_from(from).ok();
        let found = what
            .needle()
            .zip(from)
            .and_then(|(what, from)| match &self.0 {
                Repr::Ascii(s) => find_last(s.as_bytes(), &ascii(&what)?, from),
                Repr::Wide(units) => find_last(units, &what, from),
            });
        index_or_minus_one(found)
    }

    /// `s.contains(what)`.
    pub fn contains(&self, what: impl Into<JString>) -> bool {
        self.index_of(what.into()) >= 0
    }

    /// `s.startsWith(prefix)`.
    pub fn starts_with(&self, prefix: impl Into<JString>) -> bool {
        self.starts_with_at(prefix, 0)
    }

    /// `s.startsWith(prefix, offset)`.
    pub fn starts_with_at(&self, prefix: impl Into<JString>, offset: i32) -> bool {
        usize::try_from(offset).is_ok_and(|at| self.has_at(at, &prefix.into()))
    }

    /// Whether the units from `at` on begin with those of `part`.
    fn has_at(&self, at: usize, part: &JString) -> bool {
        match (&self.0, &part.0) {
            (Repr::Ascii(s), Repr::Ascii(part)) => s
                .as_bytes()
                .get(at..)
                .is_some_and(|rest| rest.starts_with(part.as_bytes())),
            (Repr::Wide(units), Repr::Wide(part)) => {
                units.get(at..).is_some_and(|rest| rest.starts_with(part))
            }
            (Repr::Wide(units), Repr::Ascii(part)) => {
                let units = units.get(at..at + part.len());
                units.is_some_and(|units| units.iter().copied().eq(part.bytes().map(u16::from)))
            }
            // The part has a unit that is not ASCII.
            (Repr::Ascii(_), Repr::Wide(_)) => false,
        }
    }

    /// `s.endsWith(suffix)`.
    pub fn ends_with(&self, suffix: impl Into<JString>) -> bool {
        let suffix = suffix.into();
        let at = self.len().checked_sub(suffix.len());
        at.is_some_and(|at| self.has_at(at, &suffix))
    }

    /// `s.equals(other)`: `false` for `null`.
    pub fn equals(&self, other: impl Text) -> bool {
        other.text().is_some_and(|other| *self == other)
    }

    /// `s.equalsIgnoreCase(other)`: `false` for `null`.
    pub fn equals_ignore_case(&self, other: impl Text) -> bool {
        other.text().is_some_and(|other| {
            self.len() == other.len() && self.compare_to_ignore_case(other) == 0
        })
    }

    /// `s.compareTo(other)`: the difference of the first units that differ,
    /// else of the lengths; not only -1, 0 or 1.
    pub fn compare_to(&self, other: impl Into<JString>) -> i32 {
        let other = other.into();
        self.units()
            .iter()
            .zip(other.units().iter())
            .find(|(a, b)| a != b)
            .map_or(self.length() - other.length(), |(a, b)| {
                i32::from(*a) - i32::from(*b)
            })
    }

    /// `s.compareToIgnoreCase(other)`, `String.CASE_INSENSITIVE_ORDER`: each
    /// character in upper case, then in lower case.
    pub fn compare_to_ignore_case(&self, other: impl Into<JString>) -> i32 {
        let other = other.into();
        let (a, b) = (self.units(), other.units());
        // The JDK looks at whole pairs only when each string has a
        // character past U+00FF.
        let pairs = [&a, &b].iter().all(|s| s.iter().any(|u| *u > 0xFF));
        let fold = |code: i32| character::to_lower_case(character::to_upper_case(code));
        let (mut i, mut k) = (0, 0);
        while i < a.len() && k < b.len() {
            if a[i] != b[k] {
                let (mut x, mut y) = (a[i].into(), b[k].into());
                if pairs {
                    // Each side goes past the pair it is at the start of.
                    (x, i) = code_point_with(&a, i);
                    (y, k) = code_point_with(&b, k);
                }
                let difference = fold(x) - fold(y);
                if difference != 0 {
                    return difference;
                }
            }
            i += 1;
            k += 1;
        }
        self.length() - other.length()
    }

    /// `s.hashCode()`.
    pub fn hash_code(&self) -> i32 {
        let add = |h: i32, unit: u16| h.wrapping_mul(31).wrapping_add(unit.into());
        match &self.0 {
            Repr::Ascii(s) => s.bytes().fold(0, |h, b| add(h, b.into())),
            Repr::Wide(units) => units.iter().fold(0, |h, u| add(h, *u)),
        }
    }

    /// `s.concat(other)`, `s + other` for two strings; `jvm::concat!(a, b)`
    /// takes any values.
    pub fn concat(&self, other: impl Into<JString>) -> JString {
        let other = other.into();
        if let (Repr::Ascii(a), Repr::Ascii(b)) = (&self.0, &other.0) {
            return JString(Repr::Ascii([&**a, &**b].concat().into()));
        }
        JString::from_units(&[&*self.units(), &*other.units()].concat())
    }

    /// `s.repeat(count)`: `OutOfMemoryError` when the JVM has no array of
    /// that length.
    pub fn repeat(&self, count: i32) -> Result<JString, Throwable> {
        let Ok(times) = usize::try_from(count) else {
            return Err(Throwable::new(
                "java.lang.IllegalArgumentException",
                format!("count is negative: {count}"),
            ));
        };
        // Its strings have one byte for each unit while all are below 256.
        let wide = matches!(&self.0, Repr::Wide(units) if units.iter().any(|u| *u > 0xFF));
        let bytes = self.len() * if wide { 2 } else { 1 };
        if bytes.saturating_mul(times) > i32::MAX as usize {
            let message = "Required length exceeds implementation limit";
            return Err(out_of_memory(message));
        }
        Ok(match &self.0 {
            Repr::Ascii(s) => JString(Repr::Ascii(s.repeat(times).into())),
            Repr::Wide(units) => JString::from_units(&units.repeat(times)),
        })
    }

    /// `s.replace(a, b)` for two strings or two `char`s: every `a`, from the
    /// left. An empty `a` is before, between and after all the units.
    pub fn replace(&self, a: impl Needle, b: impl Needle) -> JString {
        let (Some(a), Some(b)) = (a.needle(), b.needle()) else {
            return self.clone();
        };
        let units = self.units();
        let (mut out, mut done) = (Vec::new(), 0);
        while let Some(at) = find(&units, &a, done) {
            out.extend_from_slice(&units[done..at]);
            out.extend_from_slice(&b);
            done = at + a.len();
            if a.is_empty() {
                out.extend(units.get(at));
                done += 1;
            }
        }
        out.extend_from_slice(units.get(done..).unwrap_or_default());
        JString::from_units(&out)
    }

    /// `s.toUpperCase()` for the root locale: `straße` is `STRASSE`.
    pub fn to_upper_case(&self) -> JString {
        if let Repr::Ascii(s) = &self.0 {
            return JString(Repr::Ascii(s.to_ascii_uppercase().into()));
        }
        let mut units = Vec::new();
        for code in self.points() {
            let special = tables::UPPER_STRING.binary_search_by_key(&(code as u32), |e| e.0);
            match special {
                Ok(i) => units.extend(tables::UPPER_STRING[i].1.encode_utf16()),
                Err(_) => push_code_point(&mut units, character::to_upper_case(code)),
            }
        }
        JString::from_units(&units)
    }

    /// `s.toLowerCase()` for the root locale. A capital sigma at the end of a
    /// word is `ς`; next to a character other than a letter, a space or a
    /// bracket the JDK looks for the word's end by rules that are not here,
    /// and the program stops with a message.
    pub fn to_lower_case(&self) -> JString {
        if let Repr::Ascii(s) = &self.0 {
            return JString(Repr::Ascii(s.to_ascii_lowercase().into()));
        }
        let codes: Vec<i32> = self.points().collect();
        let mut units = Vec::new();
        for (i, code) in codes.iter().enumerate() {
            match code {
                0x130 => units.extend([0x69, 0x307]),
                0x3A3 => {
                    let before = i.checked_sub(1).map(|i| codes[i]);
                    let last =
                        is_letter_of_word(before) && !is_letter_of_word(codes.get(i + 1).copied());
                    units.push(if last { 0x3C2 } else { 0x3C3 });
                }
                _ => push_code_point(&mut units, character::to_lower_case(*code)),
            }
        }
        JString::from_units(&units)
    }

    /// `s.trim()`: without the characters up to U+0020 at both ends.
    pub fn trim(&self) -> JString {
        self.without_ends(|c| c <= 0x20, true, true)
    }

    /// `s.strip()`: without `Character.isWhitespace` at both ends.
    pub fn strip(&self) -> JString {
        self.without_ends(character::is_whitespace, true, true)
    }

    /// `s.stripLeading()`.
    pub fn strip_leading(&self) -> JString {
        self.without_ends(character::is_whitespace, true, false)
    }

    /// `s.stripTrailing()`.
    pub fn strip_trailing(&self) -> JString {
        self.without_ends(character::is_whitespace, false, true)
    }

    fn without_ends(&self, out: impl Fn(i32) -> bool, start: bool, end: bool) -> JString {
        // No space is a surrogate, so the units can be looked at one by one.
        let units = self.units();
        let is_out = |u: &&u16| out(i32::from(**u));
        let from = if start {
            units.iter().take_while(is_out).count()
        } else {
            0
        };
        let cut = if end {
            units[from..].iter().rev().take_while(is_out).count()
        } else {
            0
        };
        self.slice(from..units.len() - cut)
    }

    /// `s.split(regex)`: the parts between the matches, without the empty
    /// ones at the end. `"".split(",")` is one empty part.
    ///
    /// Only an expression that means a fixed text is known: plain text, an
    /// escaped character (`\\.`, `\\|`), one character in brackets (`[.]`),
    /// `\\Q..\\E` and the empty one (between all units). Any other
    /// (`\\s+`) stops the program with a message.
    pub fn split(&self, regex: impl Into<JString>) -> Array<JString> {
        self.split_limit(regex, 0)
    }

    /// `s.split(regex, limit)`: at most `limit` parts when it is positive;
    /// the empty ones at the end stay unless it is 0.
    pub fn split_limit(&self, regex: impl Into<JString>, limit: i32) -> Array<JString> {
        let regex = regex.into();
        let Some(by) = fixed_text(&regex.units()) else {
            super::unsupported(&format!("split by the regular expression {regex}"));
        };
        let units = self.units();
        let (mut parts, mut done) = (Vec::new(), 0);
        while limit <= 0 || parts.len() + 1 < limit as usize {
            // An empty match is never at the start.
            let from = if by.is_empty() { done + 1 } else { done };
            let Some(at) = find(&units, &by, from) else {
                break;
            };
            parts.push(self.slice(done..at));
            done = at + by.len();
        }
        if done == 0 && parts.is_empty() {
            return Array::of([self.clone()]);
        }
        parts.push(self.slice(done..units.len()));
        if limit == 0 {
            while parts.last().is_some_and(JString::is_empty) {
                parts.pop();
            }
        }
        parts.into()
    }

    /// `String.join(separator, parts)` for an array, a collection or single
    /// strings (`["a", "b"]`): `null` for a `None`.
    pub fn join<T: Text>(
        separator: impl Into<JString>,
        parts: impl IntoIterator<Item = T>,
    ) -> JString {
        let separator = separator.into();
        let mut units = Vec::new();
        for (i, part) in parts.into_iter().enumerate() {
            if i > 0 {
                units.extend_from_slice(&separator.units());
            }
            match part.text() {
                Some(text) => units.extend_from_slice(&text.units()),
                None => units.extend("null".encode_utf16()),
            }
        }
        JString::from_units(&units)
    }

    /// `s.lines()`: what stands before each `\n`, `\r` or `\r\n`; no empty
    /// line at the end.
    pub fn lines(&self) -> Stream<'static, JString> {
        let (text, mut start) = (self.clone(), 0);
        let next = move || {
            let goes_on = |i: &usize| !matches!(text.unit(*i), None | Some(0x0A | 0x0D));
            let end = (start..)
                .take_while(goes_on)
                .last()
                .map_or(start, |i| i + 1);
            let line = (start < text.len()).then(|| text.slice(start..end));
            start = match (text.unit(end), text.unit(end + 1)) {
                (Some(0x0D), Some(0x0A)) => end + 2,
                _ => end + 1,
            };
            line
        };
        Stream(in_turn(std::iter::from_fn(next), None))
    }
}

/// Characters that are upper or lower case and still no letters of a word
/// for the JDK, at least on one side of a sigma: it looks past them, or
/// ends the word there.
const NO_LETTERS: [(i32, i32); 19] = [
    (0xAA, 0xAA),
    (0xBA, 0xBA),
    (0x345, 0x345),
    (0x10FC, 0x10FC),
    (0x1D62, 0x1D6A),
    (0x1D78, 0x1D78),
    (0x1D9B, 0x1DBF),
    (0x2071, 0x2071),
    (0x207F, 0x207F),
    (0x2090, 0x209C),
    (0x24B6, 0x24E9),
    (0x2C7C, 0x2C7D),
    (0xA69C, 0xA69D),
    (0xA770, 0xA770),
    (0xA7F2, 0xA7F4),
    (0xA7F8, 0xA7F9),
    (0xAB5C, 0xAB5F),
    (0xAB69, 0xAB69),
    // It looks at one half of a pair only.
    (0x10000, 0x10FFFF),
];

/// Whether the character next to a capital sigma belongs to its word.
fn is_letter_of_word(code: Option<i32>) -> bool {
    let Some(code) = code else {
        return false;
    };
    if NO_LETTERS.iter().any(|(a, b)| (a..=b).contains(&&code)) {
        super::unsupported("toLowerCase of a capital sigma next to this character");
    }
    if character::is_upper_case(code) || character::is_lower_case(code) {
        return true;
    }
    if character::is_whitespace(code)
        || (code < 0x80 && b"()[]{}<>,;!?/+*=|&".contains(&(code as u8)))
    {
        return false;
    }
    super::unsupported("toLowerCase of a capital sigma next to this character")
}

/// The text a regular expression stands for, when it is a fixed one.
fn fixed_text(regex: &[u16]) -> Option<Vec<u16>> {
    let ascii = |c: char| c as u16;
    if let Some(quoted) = regex.strip_prefix(&[ascii('\\'), ascii('Q')]) {
        let quoted = quoted.strip_suffix(&[ascii('\\'), ascii('E')])?;
        return find(quoted, &[ascii('\\'), ascii('E')], 0)
            .is_none()
            .then(|| quoted.to_vec());
    }
    if let [open, c, close] = regex {
        if *open == ascii('[') && *close == ascii(']') {
            let plain = *c < 0x80 && !"^[]\\&".contains(char::from(*c as u8));
            return plain.then(|| vec![*c]);
        }
    }
    let mut text = Vec::new();
    let mut units = regex.iter().copied();
    while let Some(unit) = units.next() {
        if character::is_surrogate(unit) {
            text.push(unit);
            continue;
        }
        let c = char::from_u32(unit.into())?;
        if c == '\\' {
            let escaped = char::from_u32(units.next()?.into())?;
            text.push(match escaped {
                't' => 0x09,
                'n' => 0x0A,
                'r' => 0x0D,
                'f' => 0x0C,
                c if c.is_ascii() && !c.is_ascii_alphanumeric() => ascii(c),
                _ => return None,
            });
        } else if "^$.|?*+()[{".contains(c) {
            return None;
        } else {
            text.push(unit);
        }
    }
    // Half of a pair matches no half of a pair in the text.
    let whole = char::decode_utf16(text.iter().copied()).all(|c| c.is_ok());
    whole.then_some(text)
}

impl PartialEq for JString {
    fn eq(&self, other: &JString) -> bool {
        match (&self.0, &other.0) {
            (Repr::Ascii(a), Repr::Ascii(b)) => a == b,
            (Repr::Wide(a), Repr::Wide(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for JString {}

impl PartialEq<str> for JString {
    fn eq(&self, other: &str) -> bool {
        self.units().iter().copied().eq(other.encode_utf16())
    }
}

impl PartialEq<&str> for JString {
    fn eq(&self, other: &&str) -> bool {
        *self == **other
    }
}

/// The order of `compareTo`.
impl Ord for JString {
    fn cmp(&self, other: &JString) -> Ordering {
        self.units().cmp(&other.units())
    }
}

impl PartialOrd for JString {
    fn partial_cmp(&self, other: &JString) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for JString {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Not `hashCode()`: texts with the same one are easy to find, and
        // would all be in one place of a map of Rust.
        match &self.0 {
            Repr::Ascii(s) => s.hash(state),
            Repr::Wide(units) => units.hash(state),
        }
    }
}

impl Default for JString {
    fn default() -> JString {
        JString::new("")
    }
}

impl From<&str> for JString {
    fn from(text: &str) -> JString {
        JString::new(text)
    }
}

impl From<String> for JString {
    fn from(text: String) -> JString {
        JString::new(&text)
    }
}

impl From<&String> for JString {
    fn from(text: &String) -> JString {
        JString::new(text)
    }
}

impl From<&JString> for JString {
    fn from(text: &JString) -> JString {
        text.clone()
    }
}

/// The text as `System.out` writes it: an unpaired surrogate is `?`.
impl fmt::Display for JString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Repr::Ascii(s) => f.pad(s),
            Repr::Wide(units) => {
                let text: String = char::decode_utf16(units.iter().copied())
                    .map(|c| c.unwrap_or('?'))
                    .collect();
                f.pad(&text)
            }
        }
    }
}

impl fmt::Debug for JString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.to_string(), f)
    }
}

/// A string argument that may be `null`: a `&str`, a [`JString`], or an
/// `Option` of one.
pub trait Text {
    /// The string, `None` for `null`.
    fn text(&self) -> Option<JString>;
}

impl Text for str {
    fn text(&self) -> Option<JString> {
        Some(JString::new(self))
    }
}

impl Text for String {
    fn text(&self) -> Option<JString> {
        Some(self.into())
    }
}

impl Text for JString {
    fn text(&self) -> Option<JString> {
        Some(self.clone())
    }
}

impl<T: Text> Text for Option<T> {
    fn text(&self) -> Option<JString> {
        self.as_ref().and_then(Text::text)
    }
}

impl<T: Text + ?Sized> Text for &T {
    fn text(&self) -> Option<JString> {
        (**self).text()
    }
}

/// What `indexOf`, `lastIndexOf` and `replace` look for: a string, a `char`
/// (`u16`) or a code point (`i32`).
pub trait Needle {
    /// Its units; `None` for an `int` that is no code point.
    fn needle(&self) -> Option<Vec<u16>>;
}

impl Needle for str {
    fn needle(&self) -> Option<Vec<u16>> {
        Some(self.encode_utf16().collect())
    }
}

impl Needle for JString {
    fn needle(&self) -> Option<Vec<u16>> {
        Some(self.to_units())
    }
}

impl Needle for u16 {
    fn needle(&self) -> Option<Vec<u16>> {
        Some(vec![*self])
    }
}

impl Needle for i32 {
    fn needle(&self) -> Option<Vec<u16>> {
        character::units_of(*self).ok()
    }
}

impl<T: Needle + ?Sized> Needle for &T {
    fn needle(&self) -> Option<Vec<u16>> {
        (**self).needle()
    }
}
