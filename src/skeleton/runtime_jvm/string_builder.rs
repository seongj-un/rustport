//! `java.lang.StringBuilder`.

use std::cell::{Ref, RefCell, RefMut};
use std::fmt;
use std::rc::Rc;

use super::object::identity_methods;
use super::string::{bad_index, find, find_last, index_or_minus_one, range};
use super::{Array, JString, Object, Throwable, Value, character};

/// A Java `StringBuilder` (or `StringBuffer`). Copies are the same one. What
/// changes it gives it back, as in Java: `b.append(&1).append("x")`.
#[derive(Clone, Default)]
pub struct StringBuilder(Rc<RefCell<Vec<u16>>>);

impl StringBuilder {
    /// `new StringBuilder()`.
    pub fn new() -> StringBuilder {
        StringBuilder::default()
    }

    /// `new StringBuilder(text)`.
    pub fn from_text(text: impl Into<JString>) -> StringBuilder {
        StringBuilder(Rc::new(RefCell::new(text.into().to_units())))
    }

    fn units(&self) -> Ref<'_, Vec<u16>> {
        self.0.borrow()
    }

    fn units_mut(&self) -> RefMut<'_, Vec<u16>> {
        self.0.borrow_mut()
    }

    /// `b == other`: the same builder.
    pub fn same(&self, other: &StringBuilder) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// `b.append(x)` for any value: a `u16` is a `char`, `None` is `null`.
    pub fn append<T: Value + ?Sized>(&self, x: &T) -> &StringBuilder {
        // Its `toString()` may use this builder.
        let text = x.to_value_v().to_jstring();
        self.units_mut().extend_from_slice(&text.units());
        self
    }

    /// `b.append(chars)`.
    pub fn append_chars(&self, chars: &Array<u16>) -> &StringBuilder {
        self.units_mut().extend(chars.to_vec());
        self
    }

    /// `b.appendCodePoint(code)`.
    pub fn append_code_point(&self, code: i32) -> Result<&StringBuilder, Throwable> {
        self.units_mut().extend(character::units_of(code)?);
        Ok(self)
    }

    /// `b.insert(offset, x)` for any value.
    pub fn insert<T: Value + ?Sized>(
        &self,
        offset: i32,
        x: &T,
    ) -> Result<&StringBuilder, Throwable> {
        let text = x.to_value_v().to_jstring();
        let at = range(offset, self.length(), self.units().len())?.start;
        self.units_mut()
            .splice(at..at, text.units().iter().copied());
        Ok(self)
    }

    /// `b.delete(start, end)`: an `end` past the end is the end.
    pub fn delete(&self, start: i32, end: i32) -> Result<&StringBuilder, Throwable> {
        let at = range(start, end.min(self.length()), self.units().len())?;
        self.units_mut().drain(at);
        Ok(self)
    }

    /// `b.deleteCharAt(index)`.
    pub fn delete_char_at(&self, index: i32) -> Result<&StringBuilder, Throwable> {
        let at = self.index(index)?;
        self.units_mut().remove(at);
        Ok(self)
    }

    /// `b.replace(start, end, text)`: an `end` past the end is the end.
    pub fn replace(
        &self,
        start: i32,
        end: i32,
        text: impl Into<JString>,
    ) -> Result<&StringBuilder, Throwable> {
        let at = range(start, end.min(self.length()), self.units().len())?;
        let text = text.into();
        self.units_mut().splice(at, text.units().iter().copied());
        Ok(self)
    }

    /// `b.reverse()`: a surrogate pair keeps its order.
    pub fn reverse(&self) -> &StringBuilder {
        let mut units = self.units_mut();
        units.reverse();
        let mut i = 1;
        while i < units.len() {
            if character::is_surrogate_pair(units[i], units[i - 1]) {
                units.swap(i - 1, i);
                i += 1;
            }
            i += 1;
        }
        drop(units);
        self
    }

    /// `b.setCharAt(index, c)`.
    pub fn set_char_at(&self, index: i32, c: u16) -> Result<&StringBuilder, Throwable> {
        let at = self.index(index)?;
        self.units_mut()[at] = c;
        Ok(self)
    }

    /// `b.setLength(length)`: cut, or filled with `'\0'`.
    pub fn set_length(&self, length: i32) -> Result<&StringBuilder, Throwable> {
        let Ok(units) = usize::try_from(length) else {
            return Err(Throwable::new(
                "java.lang.StringIndexOutOfBoundsException",
                format!("String index out of range: {length}"),
            ));
        };
        self.units_mut().resize(units, 0);
        Ok(self)
    }

    fn index(&self, index: i32) -> Result<usize, Throwable> {
        usize::try_from(index)
            .ok()
            .filter(|i| *i < self.units().len())
            .ok_or_else(|| bad_index(index, self.units().len()))
    }

    /// `b.length()`.
    pub fn length(&self) -> i32 {
        self.units().len() as i32
    }

    /// `b.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.units().is_empty()
    }

    /// `b.charAt(index)`.
    pub fn char_at(&self, index: i32) -> Result<u16, Throwable> {
        self.index(index).map(|i| self.units()[i])
    }

    /// `b.indexOf(text)`.
    pub fn index_of(&self, text: impl Into<JString>) -> i32 {
        index_or_minus_one(find(&self.units(), &text.into().units(), 0))
    }

    /// `b.lastIndexOf(text)`.
    pub fn last_index_of(&self, text: impl Into<JString>) -> i32 {
        index_or_minus_one(find_last(
            &self.units(),
            &text.into().units(),
            self.units().len(),
        ))
    }

    /// `b.substring(start)`.
    pub fn substring_from(&self, start: i32) -> Result<JString, Throwable> {
        self.substring(start, self.length())
    }

    /// `b.substring(start, end)`.
    pub fn substring(&self, start: i32, end: i32) -> Result<JString, Throwable> {
        let at = range(start, end, self.units().len())?;
        Ok(JString::from_units(&self.units()[at]))
    }

    /// `b.toString()`.
    pub fn to_jstring(&self) -> JString {
        JString::from_units(&self.units())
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

/// A builder equals only itself.
impl Object for StringBuilder {
    identity_methods!("java.lang.StringBuilder");

    fn to_jstring(&self) -> JString {
        self.to_jstring()
    }
}
