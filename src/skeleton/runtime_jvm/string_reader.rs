//! `java.io.StringReader`.

use std::cell::Cell;
use std::rc::Rc;

use super::exceptions::stream_closed;
use super::reader::Source;
use super::{JString, Reader, Throwable};

/// The constructor of `java.io.StringReader`, which gives a [`Reader`].
pub struct StringReader;

impl StringReader {
    /// `new StringReader(text)`.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(text: impl Into<JString>) -> Reader {
        Reader(Rc::new(Units {
            units: text.into().to_units(),
            at: Cell::new(0),
            closed: Cell::new(false),
        }))
    }
}

struct Units {
    units: Vec<u16>,
    at: Cell<usize>,
    closed: Cell<bool>,
}

impl Source for Units {
    fn class_name(&self) -> &'static str {
        "java.io.StringReader"
    }

    fn fetch(&self, to: &mut Vec<u16>, most: usize) -> Result<(), Throwable> {
        self.ready()?;
        let rest = &self.units[self.at.get()..];
        let n = rest.len().min(most);
        to.extend_from_slice(&rest[..n]);
        self.at.set(self.at.get() + n);
        Ok(())
    }

    fn more(&self) -> bool {
        self.at.get() < self.units.len()
    }

    /// Also at the end.
    fn ready(&self) -> Result<bool, Throwable> {
        match self.closed.get() {
            true => Err(stream_closed()),
            false => Ok(true),
        }
    }

    fn close(&self) -> Result<(), Throwable> {
        self.closed.set(true);
        Ok(())
    }
}
