//! `java.io.StringWriter`.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use super::writer::{Target, part};
use super::{Array, JString, Object, Throwable, Value, Writer, hash};

/// A Java `StringWriter`: what is written to it is its text, also after
/// `close()`. Copies are the same one.
#[derive(Clone, Default)]
pub struct StringWriter(Rc<Text>);

#[derive(Default)]
struct Text(RefCell<Vec<u16>>);

impl StringWriter {
    /// `new StringWriter()`.
    pub fn new() -> StringWriter {
        StringWriter::default()
    }

    /// `w == other`: the same writer.
    pub fn same(&self, other: &StringWriter) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// `w.write(c)` for an `int`: the `char` of its low 16 bits.
    pub fn write(&self, c: i32) {
        self.0.0.borrow_mut().push(c as u16);
    }

    /// `w.write(text)` for a `String`.
    pub fn write_text(&self, text: impl Into<JString>) {
        self.0.add(&text.into());
    }

    /// `w.write(text, from, length)`: `IndexOutOfBoundsException` when the
    /// text has no such part.
    pub fn write_part(
        &self,
        text: impl Into<JString>,
        from: i32,
        length: i32,
    ) -> Result<(), Throwable> {
        self.0.part(&text.into(), from, length)
    }

    /// `w.write(chars)` for a `char[]`.
    pub fn write_chars(&self, chars: &Array<u16>) -> Result<(), Throwable> {
        self.0.units(&chars.to_vec())
    }

    /// `w.append(x)` for a text or a `char`.
    pub fn append<T: Value + ?Sized>(&self, x: &T) -> &StringWriter {
        self.0.add(&super::string_of(x));
        self
    }

    /// `w.flush()`, which does nothing.
    pub fn flush(&self) {}

    /// `w.close()`, which does nothing.
    pub fn close(&self) -> Result<(), Throwable> {
        Ok(())
    }
}

impl Text {
    fn add(&self, text: &JString) {
        self.0.borrow_mut().extend_from_slice(&text.units());
    }
}

impl Target for Text {
    fn class_name(&self) -> &'static str {
        "java.io.StringWriter"
    }

    fn units(&self, units: &[u16]) -> Result<(), Throwable> {
        self.0.borrow_mut().extend_from_slice(units);
        Ok(())
    }

    fn part(&self, text: &JString, from: i32, length: i32) -> Result<(), Throwable> {
        let class = "java.lang.IndexOutOfBoundsException";
        self.add(&part(text, from, length, class)?);
        Ok(())
    }

    fn flush(&self) -> Result<(), Throwable> {
        Ok(())
    }

    fn close(&self) -> Result<(), Throwable> {
        Ok(())
    }
}

impl From<StringWriter> for Writer {
    fn from(w: StringWriter) -> Writer {
        Writer(w.0)
    }
}

impl Object for StringWriter {
    fn class_name(&self) -> &str {
        self.0.class_name()
    }

    fn equals(&self, other: &StringWriter) -> bool {
        self.same(other)
    }

    fn same(&self, other: &StringWriter) -> bool {
        self.same(other)
    }

    fn hash_code(&self) -> i32 {
        hash::identity(&self.0)
    }

    /// The text.
    fn to_jstring(&self) -> JString {
        JString::from_units(&self.0.0.borrow())
    }
}

impl fmt::Debug for StringWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_jstring().fmt(f)
    }
}
