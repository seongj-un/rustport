//! `java.lang.String`.

use std::fmt;
use std::rc::Rc;

/// A Java `String`: a sequence of UTF-16 units (`char`), which may hold an
/// unpaired surrogate. Copies share the text.
///
/// A Rust `String` cannot hold an unpaired surrogate, and Java programs
/// make them all the time without showing them: `for (char c :
/// s.toCharArray()) r += c` holds half of an emoji after every other step.
/// So the units themselves are kept: as one byte each while all of them are
/// ASCII, else as `u16`. Both make `charAt` and `length` take no longer
/// for a long string than for a short one.
#[derive(Clone)]
pub struct JString(Repr);

#[derive(Clone)]
enum Repr {
    /// Only ASCII.
    Ascii(Rc<str>),
    /// At least one unit that is not ASCII.
    Wide(Rc<[u16]>),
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
    pub fn from_units(units: &[u16]) -> JString {
        if units.iter().all(|u| *u < 0x80) {
            let text: String = units.iter().map(|u| char::from(*u as u8)).collect();
            JString(Repr::Ascii(text.into()))
        } else {
            JString(Repr::Wide(units.into()))
        }
    }

    /// `s.length()`: UTF-16 units, so 2 for an emoji.
    pub fn length(&self) -> i32 {
        self.units() as i32
    }

    fn units(&self) -> usize {
        match &self.0 {
            Repr::Ascii(s) => s.len(),
            Repr::Wide(units) => units.len(),
        }
    }

    /// `s.trim()`: without the characters up to U+0020 at both ends.
    pub fn trim(&self) -> JString {
        let units = self.to_char_array();
        let start = units.iter().take_while(|u| **u <= 0x20).count();
        let end = units[start..]
            .iter()
            .rev()
            .take_while(|u| **u <= 0x20)
            .count();
        JString::from_units(&units[start..units.len() - end])
    }

    /// `s.toCharArray()`.
    pub fn to_char_array(&self) -> Vec<u16> {
        match &self.0 {
            Repr::Ascii(s) => s.bytes().map(u16::from).collect(),
            Repr::Wide(units) => units.to_vec(),
        }
    }

    /// `s.concat(other)`, `s + other`.
    pub fn concat(&self, other: impl Into<JString>) -> JString {
        let other = other.into();
        if let (Repr::Ascii(a), Repr::Ascii(b)) = (&self.0, &other.0) {
            return JString(Repr::Ascii([&**a, &**b].concat().into()));
        }
        let mut units = self.to_char_array();
        units.extend(other.to_char_array());
        JString(Repr::Wide(units.into()))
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
