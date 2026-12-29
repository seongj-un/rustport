//! `java.io.Writer`.

use std::rc::Rc;

use super::object::identity_object;
use super::{Array, JString, Throwable, V, Value, string_of};

/// A Java `Writer`: an `OutputStreamWriter`, a `FileWriter`, or one of the
/// writers with a type of their own. Copies are the same one.
///
/// As in Java, what a `FileWriter` or a `BufferedWriter` was given may wait
/// until `flush()` or `close()`, and is lost at the end of a program that
/// does neither.
#[derive(Clone)]
pub struct Writer(pub(super) Rc<dyn Target>);

/// What a [`Writer`] writes to.
pub(super) trait Target {
    fn class_name(&self) -> &'static str;

    /// `write(char[])`.
    fn units(&self, units: &[u16]) -> Result<(), Throwable>;

    /// `write(int)`.
    fn unit(&self, unit: u16) -> Result<(), Throwable> {
        self.units(&[unit])
    }

    /// `write(text, from, length)`, which checks the range in its own way.
    fn part(&self, text: &JString, from: i32, length: i32) -> Result<(), Throwable>;

    /// `write(text)`.
    fn text(&self, text: &JString) -> Result<(), Throwable> {
        self.part(text, 0, text.length())
    }

    fn flush(&self) -> Result<(), Throwable>;

    fn close(&self) -> Result<(), Throwable>;

    /// `checkError()` of a `PrintWriter`.
    fn check_error(&self) -> Option<bool> {
        None
    }

    /// `append(x)`: a `char` is written as one.
    fn append(&self, x: &V) -> Result<(), Throwable> {
        match x {
            V::Char(unit) => self.unit(*unit),
            _ => self.text(&string_of(x)),
        }
    }
}

/// The units of that part of the text. The exception that `class` names
/// when there is no such part.
pub(super) fn part(
    text: &JString,
    from: i32,
    length: i32,
    class: &str,
) -> Result<JString, Throwable> {
    let (size, end) = (text.length(), from.wrapping_add(length));
    if from < 0 || from > end || end > size {
        let message = format!("Range [{from}, {end}) out of bounds for length {size}");
        return Err(Throwable::new(class, message));
    }
    text.substring(from, end)
}

impl Writer {
    /// `w == other`: the same writer.
    pub fn same(&self, other: &Writer) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }

    /// `w.write(c)` for an `int`: the `char` of its low 16 bits.
    pub fn write(&self, c: i32) -> Result<(), Throwable> {
        self.0.unit(c as u16)
    }

    /// `w.write(text)` for a `String`.
    pub fn write_text(&self, text: impl Into<JString>) -> Result<(), Throwable> {
        self.0.text(&text.into())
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
    pub fn append<T: Value + ?Sized>(&self, x: &T) -> Result<&Writer, Throwable> {
        self.0.append(&x.to_value_v())?;
        Ok(self)
    }

    /// `w.flush()`: what waits goes out.
    pub fn flush(&self) -> Result<(), Throwable> {
        self.0.flush()
    }

    /// `w.close()`, which flushes it and closes what it writes to.
    pub fn close(&self) -> Result<(), Throwable> {
        self.0.close()
    }
}

identity_object!(Writer, |w: &Writer| w.0.class_name());
