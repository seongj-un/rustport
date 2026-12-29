//! `java.io.BufferedReader`.

use std::cell::RefCell;
use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

use super::exceptions::{illegal_argument, stream_closed};
use super::reader::Source;
use super::{JString, Object, Reader, Throwable};

/// A Java `BufferedReader`: a [`Reader`], whose methods it has too, that
/// gives lines. Copies are the same one, and take turns.
#[derive(Clone)]
pub struct BufferedReader {
    lines: Rc<Lines>,
    reader: Reader,
}

struct Lines {
    from: Reader,
    size: usize,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    /// The units that are read and not yet given are those from `at` on.
    units: Vec<u16>,
    at: usize,
    /// The line before ended with `\r`: a `\n` right after it belongs to it.
    skip_newline: bool,
    closed: bool,
}

const NEWLINE: u16 = 0x0A;
const RETURN: u16 = 0x0D;

impl BufferedReader {
    /// `new BufferedReader(reader)`.
    pub fn new(reader: impl Into<Reader>) -> BufferedReader {
        BufferedReader::over(reader.into(), 8192)
    }

    /// `new BufferedReader(reader, size)`: `size` is how much it reads ahead.
    pub fn with_size(reader: impl Into<Reader>, size: i32) -> Result<BufferedReader, Throwable> {
        if size <= 0 {
            return Err(illegal_argument("Buffer size <= 0"));
        }
        Ok(BufferedReader::over(reader.into(), size as usize))
    }

    fn over(from: Reader, size: usize) -> BufferedReader {
        let lines = Rc::new(Lines {
            from,
            size,
            state: RefCell::default(),
        });
        let reader = Reader(lines.clone());
        BufferedReader { lines, reader }
    }

    /// `r.readLine()`: the next line without its `\n`, `\r` or `\r\n`,
    /// `None` at the end. `while ((line = r.readLine()) != null)` is
    /// `while let Some(line) = r.read_line()?`.
    pub fn read_line(&self) -> Result<Option<JString>, Throwable> {
        let state = &mut *self.lines.state.borrow_mut();
        if state.closed {
            return Err(stream_closed());
        }
        let mut line = Vec::new();
        while self.lines.fill(state)? {
            let rest = &state.units[state.at..];
            let end = rest.iter().position(|c| [NEWLINE, RETURN].contains(c));
            let Some(end) = end else {
                line.extend_from_slice(rest);
                state.at = state.units.len();
                continue;
            };
            line.extend_from_slice(&rest[..end]);
            state.skip_newline = rest[end] == RETURN;
            state.at += end + 1;
            return Ok(Some(JString::from_units(&line)));
        }
        Ok((!line.is_empty()).then(|| JString::from_units(&line)))
    }
}

impl Lines {
    /// Whether there is a unit to give, which it reads when there is none.
    fn fill(&self, state: &mut State) -> Result<bool, Throwable> {
        while self.pass_newline(state)? {}
        Ok(state.at < state.units.len())
    }

    /// Whether the next unit was the `\n` of a line that is given, which is
    /// passed then. It reads at most once, when there is no next unit.
    fn pass_newline(&self, state: &mut State) -> Result<bool, Throwable> {
        if state.at == state.units.len() {
            state.units.clear();
            state.at = 0;
            let read = self.from.0.fetch(&mut state.units, self.size);
            if read.is_err() {
                // What came before the exception is lost.
                state.units.clear();
            }
            read?;
        }
        let Some(&first) = state.units.get(state.at) else {
            return Ok(false);
        };
        let passed = std::mem::take(&mut state.skip_newline) && first == NEWLINE;
        state.at += usize::from(passed);
        Ok(passed)
    }
}

impl Source for Lines {
    fn class_name(&self) -> &'static str {
        "java.io.BufferedReader"
    }

    fn fetch(&self, to: &mut Vec<u16>, most: usize) -> Result<(), Throwable> {
        let state = &mut *self.state.borrow_mut();
        if state.closed {
            return Err(stream_closed());
        }
        let end = to.len() + most;
        while to.len() < end {
            let (had, room) = (to.len(), end - to.len());
            let empty = state.at == state.units.len();
            if empty && room >= self.size && !state.skip_newline {
                self.from.0.fetch(to, room)?;
            } else if self.fill(state)? {
                let rest = &state.units[state.at..];
                let n = rest.len().min(room);
                to.extend_from_slice(&rest[..n]);
                state.at += n;
            }
            if to.len() == had || !self.from.0.more() {
                break;
            }
        }
        Ok(())
    }

    fn more(&self) -> bool {
        let state = self.state.borrow();
        state.at < state.units.len() || self.from.0.more()
    }

    fn ready(&self) -> Result<bool, Throwable> {
        let state = &mut *self.state.borrow_mut();
        if state.closed {
            return Err(stream_closed());
        }
        if state.skip_newline {
            if state.at == state.units.len() && !self.from.0.ready()? {
                return Ok(false);
            }
            // What is wrong after the `\n` is for the next read to say.
            self.pass_newline(state)?;
        }
        Ok(state.at < state.units.len() || self.from.0.ready()?)
    }

    fn close(&self) -> Result<(), Throwable> {
        let state = &mut *self.state.borrow_mut();
        if state.closed {
            return Ok(());
        }
        state.closed = true;
        self.from.close()
    }
}

/// The methods of a `Reader`.
impl Deref for BufferedReader {
    type Target = Reader;

    fn deref(&self) -> &Reader {
        &self.reader
    }
}

impl From<BufferedReader> for Reader {
    fn from(r: BufferedReader) -> Reader {
        r.reader
    }
}

impl Object for BufferedReader {
    fn class_name(&self) -> &str {
        self.lines.class_name()
    }

    fn equals(&self, other: &BufferedReader) -> bool {
        self.same(other)
    }

    fn same(&self, other: &BufferedReader) -> bool {
        self.reader.same(other)
    }

    fn hash_code(&self) -> i32 {
        self.reader.hash_code()
    }

    fn to_jstring(&self) -> JString {
        self.reader.to_jstring()
    }
}

impl fmt::Debug for BufferedReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.reader.fmt(f)
    }
}
