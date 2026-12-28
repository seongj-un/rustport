//! `java.lang.StringBuilder`.

use std::fmt;

use super::character;
use super::string::{bad_index, find, find_last, index_or_minus_one, range};
use super::{JString, Throwable, V, Value};

/// A Java `StringBuilder` (or `StringBuffer`). What changes it gives it
/// back, as in Java: `b.append(1).append("x")`.
#[derive(Clone, Default)]
pub struct StringBuilder(Vec<u16>);

impl StringBuilder {
    /// `new StringBuilder()`.
    pub fn new() -> StringBuilder {
        StringBuilder::default()
    }

    /// `new StringBuilder(text)`.
    pub fn from_text(text: impl Into<JString>) -> StringBuilder {
        StringBuilder(text.into().to_char_array())
    }

    /// `b.append(x)` for any value: a `u16` is a `char`, `None` is `null`.
    pub fn append(&mut self, x: impl Value) -> &mut StringBuilder {
        self.0.extend_from_slice(&x.value().text().units());
        self
    }

    /// `b.append(chars)`.
    pub fn append_chars(&mut self, chars: &[u16]) -> &mut StringBuilder {
        self.0.extend_from_slice(chars);
        self
    }

    /// `b.appendCodePoint(code)`.
    pub fn append_code_point(&mut self, code: i32) -> Result<&mut StringBuilder, Throwable> {
        self.0.extend(character::to_chars(code)?);
        Ok(self)
    }

    /// `b.insert(offset, x)` for any value.
    pub fn insert(&mut self, offset: i32, x: impl Value) -> Result<&mut StringBuilder, Throwable> {
        let at = range(offset, self.length(), self.0.len())?.start;
        self.0
            .splice(at..at, x.value().text().units().iter().copied());
        Ok(self)
    }

    /// `b.delete(start, end)`: an `end` past the end is the end.
    pub fn delete(&mut self, start: i32, end: i32) -> Result<&mut StringBuilder, Throwable> {
        let at = range(start, end.min(self.length()), self.0.len())?;
        self.0.drain(at);
        Ok(self)
    }

    /// `b.deleteCharAt(index)`.
    pub fn delete_char_at(&mut self, index: i32) -> Result<&mut StringBuilder, Throwable> {
        let at = self.index(index)?;
        self.0.remove(at);
        Ok(self)
    }

    /// `b.replace(start, end, text)`: an `end` past the end is the end.
    pub fn replace(
        &mut self,
        start: i32,
        end: i32,
        text: impl Into<JString>,
    ) -> Result<&mut StringBuilder, Throwable> {
        let at = range(start, end.min(self.length()), self.0.len())?;
        self.0.splice(at, text.into().units().iter().copied());
        Ok(self)
    }

    /// `b.reverse()`: a surrogate pair keeps its order.
    pub fn reverse(&mut self) -> &mut StringBuilder {
        let units: Vec<u16> = self.0.drain(..).rev().collect();
        let mut i = 0;
        while i < units.len() {
            match units.get(i + 1) {
                Some(next) if character::is_surrogate_pair(*next, units[i]) => {
                    self.0.extend([*next, units[i]]);
                    i += 2;
                }
                _ => {
                    self.0.push(units[i]);
                    i += 1;
                }
            }
        }
        self
    }

    /// `b.setCharAt(index, c)`.
    pub fn set_char_at(&mut self, index: i32, c: u16) -> Result<&mut StringBuilder, Throwable> {
        let at = self.index(index)?;
        self.0[at] = c;
        Ok(self)
    }

    /// `b.setLength(length)`: cut, or filled with `'\0'`.
    pub fn set_length(&mut self, length: i32) -> Result<&mut StringBuilder, Throwable> {
        let Ok(units) = usize::try_from(length) else {
            return Err(Throwable::new(
                "java.lang.StringIndexOutOfBoundsException",
                format!("String index out of range: {length}"),
            ));
        };
        self.0.resize(units, 0);
        Ok(self)
    }

    fn index(&self, index: i32) -> Result<usize, Throwable> {
        usize::try_from(index)
            .ok()
            .filter(|i| *i < self.0.len())
            .ok_or_else(|| bad_index(index, self.0.len()))
    }

    /// `b.length()`.
    pub fn length(&self) -> i32 {
        self.0.len() as i32
    }

    /// `b.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `b.charAt(index)`.
    pub fn char_at(&self, index: i32) -> Result<u16, Throwable> {
        self.index(index).map(|i| self.0[i])
    }

    /// `b.indexOf(text)`.
    pub fn index_of(&self, text: impl Into<JString>) -> i32 {
        index_or_minus_one(find(&self.0, &text.into().units(), 0))
    }

    /// `b.lastIndexOf(text)`.
    pub fn last_index_of(&self, text: impl Into<JString>) -> i32 {
        index_or_minus_one(find_last(&self.0, &text.into().units(), self.0.len()))
    }

    /// `b.substring(start)`.
    pub fn substring_from(&self, start: i32) -> Result<JString, Throwable> {
        self.substring(start, self.length())
    }

    /// `b.substring(start, end)`.
    pub fn substring(&self, start: i32, end: i32) -> Result<JString, Throwable> {
        let at = range(start, end, self.0.len())?;
        Ok(JString::from_units(&self.0[at]))
    }

    /// `b.toString()`.
    pub fn to_jstring(&self) -> JString {
        JString::from_units(&self.0)
    }
}

impl fmt::Display for StringBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_jstring().fmt(f)
    }
}

impl fmt::Debug for StringBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.to_jstring(), f)
    }
}

impl Value for StringBuilder {
    fn value(&self) -> V {
        V::object("java.lang.StringBuilder", self.to_jstring(), None)
    }
}
