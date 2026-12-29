//! `java.io.BufferedWriter`.

use std::cell::RefCell;
use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

use super::exceptions::{illegal_argument, stream_closed};
use super::output_stream_writer::both;
use super::writer::{Target, part};
use super::{JString, Object, Throwable, Writer};

/// A Java `BufferedWriter`: a [`Writer`], whose methods it has too, that
/// keeps up to 8192 characters until there are more, a `flush()` or the
/// `close()`. Copies are the same one.
#[derive(Clone)]
pub struct BufferedWriter(Writer);

struct Buffer {
    to: Writer,
    size: usize,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    units: Vec<u16>,
    closed: bool,
}

impl BufferedWriter {
    /// `new BufferedWriter(to)`.
    pub fn new(to: impl Into<Writer>) -> BufferedWriter {
        BufferedWriter::over(to.into(), 8192)
    }

    /// `new BufferedWriter(to, size)`: `size` is how much it keeps.
    pub fn with_size(to: impl Into<Writer>, size: i32) -> Result<BufferedWriter, Throwable> {
        if size <= 0 {
            return Err(illegal_argument("Buffer size <= 0"));
        }
        Ok(BufferedWriter::over(to.into(), size as usize))
    }

    fn over(to: Writer, size: usize) -> BufferedWriter {
        BufferedWriter(Writer(Rc::new(Buffer {
            to,
            size,
            state: RefCell::default(),
        })))
    }

    /// `w.newLine()`.
    pub fn new_line(&self) -> Result<(), Throwable> {
        self.write_text("\n")
    }
}

impl Buffer {
    fn open<R>(
        &self,
        body: impl FnOnce(&mut State) -> Result<R, Throwable>,
    ) -> Result<R, Throwable> {
        let state = &mut *self.state.borrow_mut();
        match state.closed {
            true => Err(stream_closed()),
            false => body(state),
        }
    }

    /// What it keeps stays when that fails.
    fn send(&self, state: &mut State) -> Result<(), Throwable> {
        if !state.units.is_empty() {
            self.to.0.units(&state.units)?;
            state.units.clear();
        }
        Ok(())
    }

    fn room(&self, state: &State) -> usize {
        self.size - state.units.len()
    }

    fn add(&self, state: &mut State, units: &[u16]) -> Result<(), Throwable> {
        state.units.extend_from_slice(units);
        match self.room(state) {
            0 => self.send(state),
            _ => Ok(()),
        }
    }
}

impl Target for Buffer {
    fn class_name(&self) -> &'static str {
        "java.io.BufferedWriter"
    }

    fn units(&self, units: &[u16]) -> Result<(), Throwable> {
        self.open(|state| {
            if units.len() >= self.size {
                self.send(state)?;
                return self.to.0.units(units);
            }
            let mut rest = units;
            while !rest.is_empty() {
                let now;
                (now, rest) = rest.split_at(rest.len().min(self.room(state)));
                self.add(state, now)?;
            }
            Ok(())
        })
    }

    fn unit(&self, unit: u16) -> Result<(), Throwable> {
        self.open(|state| {
            if self.room(state) == 0 {
                self.send(state)?;
            }
            state.units.push(unit);
            Ok(())
        })
    }

    /// It looks at the range piece by piece, as far as each has room.
    fn part(&self, text: &JString, from: i32, length: i32) -> Result<(), Throwable> {
        let class = "java.lang.StringIndexOutOfBoundsException";
        self.open(|state| {
            let (mut at, end) = (from, from.wrapping_add(length));
            while at < end {
                let room = self.room(state).min(i32::MAX as usize) as i32;
                let n = room.min(end.saturating_sub(at));
                self.add(state, &part(text, at, n, class)?.units())?;
                at += n;
            }
            Ok(())
        })
    }

    fn flush(&self) -> Result<(), Throwable> {
        self.open(|state| {
            self.send(state)?;
            self.to.flush()
        })
    }

    fn close(&self) -> Result<(), Throwable> {
        let state = &mut *self.state.borrow_mut();
        if state.closed {
            return Ok(());
        }
        let sent = self.send(state);
        state.closed = true;
        both(sent, self.to.close())
    }
}

/// The methods of a `Writer`.
impl Deref for BufferedWriter {
    type Target = Writer;

    fn deref(&self) -> &Writer {
        &self.0
    }
}

impl From<BufferedWriter> for Writer {
    fn from(w: BufferedWriter) -> Writer {
        w.0
    }
}

impl Object for BufferedWriter {
    fn class_name(&self) -> &str {
        self.0.0.class_name()
    }

    fn equals(&self, other: &BufferedWriter) -> bool {
        self.same(other)
    }

    fn same(&self, other: &BufferedWriter) -> bool {
        self.0.same(other)
    }

    fn hash_code(&self) -> i32 {
        self.0.hash_code()
    }

    fn to_jstring(&self) -> JString {
        self.0.to_jstring()
    }
}

impl fmt::Debug for BufferedWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
