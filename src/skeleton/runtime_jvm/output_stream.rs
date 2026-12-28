//! `java.io.OutputStream`.

use std::rc::Rc;

use super::object::identity_object;
use super::{Array, PrintStream, Throwable};

/// A Java `OutputStream`: a `FileOutputStream`, or a `PrintStream` such as
/// `System.out`. Copies are the same one.
#[derive(Clone)]
pub struct OutputStream(pub(super) Rc<dyn Sink>);

/// What an [`OutputStream`] writes to.
pub(super) trait Sink {
    fn class_name(&self) -> &'static str;

    fn byte(&self, b: u8) -> Result<(), Throwable> {
        self.bytes(&[b])
    }

    fn bytes(&self, bytes: &[u8]) -> Result<(), Throwable>;

    /// `write(bytes, from, length)`, which checks the range in its own way.
    fn part(&self, bytes: &Array<i8>, from: i32, length: i32) -> Result<(), Throwable>;

    fn flush(&self) -> Result<(), Throwable>;

    fn close(&self) -> Result<(), Throwable>;

    /// `checkError()` of a `PrintStream`.
    fn check_error(&self) -> Option<bool> {
        None
    }
}

impl OutputStream {
    /// `o == other`: the same stream.
    pub fn same(&self, other: &OutputStream) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }

    /// `o.write(b)`: the low 8 bits, as one byte.
    pub fn write(&self, b: i32) -> Result<(), Throwable> {
        self.0.byte(b as u8)
    }

    /// `o.write(bytes)`.
    pub fn write_bytes(&self, bytes: &Array<i8>) -> Result<(), Throwable> {
        self.write_part(bytes, 0, bytes.length())
    }

    /// `o.write(bytes, from, length)`: `IndexOutOfBoundsException` when the
    /// array has no such part.
    pub fn write_part(&self, bytes: &Array<i8>, from: i32, length: i32) -> Result<(), Throwable> {
        self.0.part(bytes, from, length)
    }

    /// `o.flush()`.
    pub fn flush(&self) -> Result<(), Throwable> {
        self.0.flush()
    }

    /// `o.close()`.
    pub fn close(&self) -> Result<(), Throwable> {
        self.0.close()
    }
}

/// The bytes of that part of the array, `None` when there is no such part.
pub(super) fn part(bytes: &Array<i8>, from: i32, length: i32) -> Option<Vec<u8>> {
    let from = usize::try_from(from).ok()?;
    let end = from.checked_add(length.try_into().ok()?)?;
    bytes.with(|bytes| Some(bytes.get(from..end)?.iter().map(|b| *b as u8).collect()))
}

impl From<PrintStream> for OutputStream {
    fn from(p: PrintStream) -> OutputStream {
        OutputStream(p.0)
    }
}

identity_object!(OutputStream, |o: &OutputStream| o.0.class_name());
