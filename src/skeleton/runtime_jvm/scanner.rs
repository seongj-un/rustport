//! `java.util.Scanner`.

use std::fs::OpenOptions;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use super::exceptions::no_such_element;
use super::object::identity_object;
use super::{
    File, InputStream, InputStreamReader, JString, OrThrow, Path, Reader, StringReader, Throwable,
    character, disk, files, scanned,
};

/// A Java `Scanner`: tokens between white space, numbers, and lines. Copies
/// are the same one, and take turns.
///
/// It reads ahead: a second `Scanner` of `System.in` does not see what the
/// first has read. A closed one throws `IllegalStateException`.
#[derive(Clone)]
pub struct Scanner(Rc<RefCell<State>>);

struct State {
    /// `None` once the scanner is closed.
    from: Option<Reader>,
    /// The units that are read and not yet given are those from `at` on.
    units: Vec<u16>,
    at: usize,
    /// How many units it keeps at most. It grows for a longer token.
    size: usize,
    /// There is nothing more to read.
    ended: bool,
    /// The last look was `hasNextLine()`, and there was one.
    line_seen: bool,
    /// That line, once the scanner is closed: `nextLine()` still gives it.
    last_line: Option<JString>,
}

/// A line without its end, and with it.
struct Line {
    text: Range<usize>,
    end: usize,
}

fn is_space(unit: &u16) -> bool {
    character::is_whitespace(*unit)
}

/// The ends of a line. (`BufferedReader` knows the first two only.)
fn ends_line(unit: &u16) -> bool {
    matches!(unit, 0x0A | 0x0D | 0x85 | 0x2028 | 0x2029)
}

fn mismatch(message: Option<JString>) -> Throwable {
    Throwable::new("java.util.InputMismatchException", message)
}

impl State {
    fn rest(&self) -> &[u16] {
        &self.units[self.at..]
    }

    /// Reads more units; `at` stays at the same one.
    fn more(&mut self) {
        if self.units.len() == self.size {
            if self.at > 0 {
                self.units.drain(..self.at);
                self.at = 0;
            } else {
                self.size *= 2;
            }
        }
        let had = self.units.len();
        // An `IOException` is the end, also of a closed `System.in`.
        if let Some(from) = &self.from {
            let read = from.0.fetch(&mut self.units, self.size - had);
            if read.is_err() {
                self.units.truncate(had);
            }
        }
        self.ended = self.units.len() == had;
    }

    /// How much white space is next, once the unit after it is known.
    fn spaces(&mut self) -> usize {
        let mut n = 0;
        loop {
            n += self.rest()[n..].iter().take_while(|c| is_space(c)).count();
            if n < self.rest().len() || self.ended {
                return n;
            }
            self.more();
        }
    }

    /// The next token, if there is one. The white space before it is given,
    /// unless this is only a look.
    fn token(&mut self, look: bool) -> Option<Range<usize>> {
        let mut start = self.spaces();
        if !look {
            self.at += start;
            start = 0;
        }
        let mut n = start;
        loop {
            let rest = &self.rest()[n..];
            if let Some(length) = rest.iter().position(is_space) {
                return Some(self.at + start..self.at + n + length);
            }
            n += rest.len();
            if self.ended {
                return (n > start).then_some(self.at + start..self.at + n);
            }
            self.more();
        }
    }

    /// The next line, if there is one.
    fn line(&mut self) -> Option<Line> {
        let mut n = 0;
        loop {
            let rest = self.rest();
            n += rest[n..].iter().take_while(|c| !ends_line(c)).count();
            let end = match rest[n..] {
                [0x0D, 0x0A, ..] => Some(n + 2),
                // The `\n` of it may still come.
                [0x0D] if !self.ended => None,
                [_, ..] => Some(n + 1),
                [] => (self.ended && n > 0).then_some(n),
            };
            if let Some(end) = end {
                return Some(Line {
                    text: self.at..self.at + n,
                    end: self.at + end,
                });
            }
            if self.ended {
                return None;
            }
            self.more();
        }
    }

    /// The next token as `read` understands it. One that it does not
    /// understand stays.
    fn next_as<T>(&mut self, read: scanned::Read<T>) -> Result<T, Throwable> {
        self.line_seen = false;
        let token = self.token(false).ok_or_else(no_such_element)?;
        let value = read(&self.units[token.clone()]).map_err(mismatch)?;
        self.at = token.end;
        Ok(value)
    }

    /// Whether [`next_as`](State::next_as) would give a value.
    fn next_is<T>(&mut self, read: scanned::Read<T>) -> bool {
        self.line_seen = false;
        self.token(true)
            .is_some_and(|token| read(&self.units[token]).is_ok())
    }
}

impl Scanner {
    /// `new Scanner(from)`, also with the charset UTF-8.
    pub fn new(from: InputStream) -> Scanner {
        Scanner::over(InputStreamReader::new(from))
    }

    /// `new Scanner(text)` for a `String`.
    pub fn from_text(text: impl Into<JString>) -> Scanner {
        Scanner::over(StringReader::new(text))
    }

    /// `new Scanner(file)` for a `File` or a `Path`. What is not UTF-8 is
    /// the end of a `File`, and U+FFFD in a `Path`, as in the JDK.
    pub fn from_file(file: &impl Scanned) -> Result<Scanner, Throwable> {
        Ok(Scanner::over(file.open_to_scan()?))
    }

    fn over(from: Reader) -> Scanner {
        Scanner(Rc::new(RefCell::new(State {
            from: Some(from),
            units: Vec::new(),
            at: 0,
            size: 1024,
            ended: false,
            line_seen: false,
            last_line: None,
        })))
    }

    /// `s == other`: the same scanner.
    pub fn same(&self, other: &Scanner) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn open<T>(
        &self,
        body: impl FnOnce(&mut State) -> Result<T, Throwable>,
    ) -> Result<T, Throwable> {
        let state = &mut *self.0.borrow_mut();
        if state.from.is_none() {
            return Err(Throwable::new(
                "java.lang.IllegalStateException",
                "Scanner closed",
            ));
        }
        body(state)
    }

    fn value<T>(&self, read: scanned::Read<T>) -> Result<T, Throwable> {
        self.0.borrow_mut().last_line = None;
        self.open(|state| state.next_as(read))
    }

    fn look(&self, body: impl FnOnce(&mut State) -> bool) -> bool {
        self.open(|state| Ok(body(state))).or_throw()
    }

    /// `s.hasNext()`: whether there is one more token.
    pub fn has_next(&self) -> bool {
        self.look(|state| state.spaces() < state.rest().len())
    }

    /// `s.next()`: the next token.
    pub fn next(&self) -> Result<JString, Throwable> {
        self.open(|state| state.next_as(|token| Ok(JString::from_units(token))))
    }

    /// `s.hasNextLine()`: whether there is one more line, also an empty one.
    pub fn has_next_line(&self) -> bool {
        self.look(|state| {
            state.line_seen = state.line().is_some();
            state.line_seen
        })
    }

    /// `s.nextLine()`: the rest of the line without its end. After
    /// `nextInt()` that is what stands behind the number.
    pub fn next_line(&self) -> Result<JString, Throwable> {
        if let Some(line) = self.0.borrow_mut().last_line.take() {
            return Ok(line);
        }
        self.open(|state| {
            state.line_seen = false;
            let line = state.line().ok_or_else(|| {
                Throwable::new("java.util.NoSuchElementException", "No line found")
            })?;
            state.at = line.end;
            Ok(JString::from_units(&state.units[line.text]))
        })
    }

    /// `s.hasNextInt()`: whether [`next_int`](Self::next_int) gives one.
    pub fn has_next_int(&self) -> bool {
        self.look(|state| state.next_is(scanned::int))
    }

    /// `s.nextInt()`: `InputMismatchException` for another token, which
    /// stays the next. Commas may stand between the thousands.
    pub fn next_int(&self) -> Result<i32, Throwable> {
        self.value(scanned::int)
    }

    /// `s.hasNextLong()`.
    pub fn has_next_long(&self) -> bool {
        self.look(|state| state.next_is(scanned::long))
    }

    /// `s.nextLong()`, as [`next_int`](Self::next_int).
    pub fn next_long(&self) -> Result<i64, Throwable> {
        self.value(scanned::long)
    }

    /// `s.hasNextDouble()`.
    pub fn has_next_double(&self) -> bool {
        self.look(|state| state.next_is(scanned::double))
    }

    /// `s.nextDouble()`, as [`next_int`](Self::next_int).
    pub fn next_double(&self) -> Result<f64, Throwable> {
        self.value(scanned::double)
    }

    /// `s.hasNextBoolean()`.
    pub fn has_next_boolean(&self) -> bool {
        self.look(|state| state.next_is(scanned::boolean))
    }

    /// `s.nextBoolean()`: `true` or `false`, in capitals or not.
    pub fn next_boolean(&self) -> Result<bool, Throwable> {
        self.value(scanned::boolean)
    }

    /// `s.close()`, which closes what it reads from too: after that a new
    /// `Scanner` of `System.in` finds nothing.
    pub fn close(&self) {
        let state = &mut *self.0.borrow_mut();
        if let Some(from) = state.from.take() {
            _ = from.close();
            if state.line_seen {
                let line = state.line().map(|line| line.text);
                state.last_line = line.map(|text| JString::from_units(&state.units[text]));
            }
        }
    }
}

identity_object!(Scanner, |_| "java.util.Scanner");

/// What [`Scanner::from_file`] opens: a `File` or a `Path`.
pub trait Scanned {
    #[doc(hidden)]
    fn open_to_scan(&self) -> Result<Reader, Throwable>;
}

impl Scanned for File {
    fn open_to_scan(&self) -> Result<Reader, Throwable> {
        let file = disk::open_stream(&self.get_path(), OpenOptions::new().read(true))?;
        let from = InputStream::of_file(file);
        Ok(InputStreamReader::made(
            from,
            "sun.nio.cs.StreamDecoder",
            true,
        ))
    }
}

impl Scanned for Path {
    fn open_to_scan(&self) -> Result<Reader, Throwable> {
        Ok(InputStreamReader::new(files::open_to_read(self)?))
    }
}
