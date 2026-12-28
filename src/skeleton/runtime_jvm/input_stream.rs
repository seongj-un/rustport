//! `java.io.InputStream`: `System.in` and the files that are read.

use std::cell::RefCell;
use std::io::{ErrorKind, Read};
use std::rc::Rc;

use super::exceptions::{io_error, stream_closed};
use super::object::identity_object;
use super::{Array, Throwable};

/// A Java `InputStream`: `System.in` or a `FileInputStream`. Copies are the
/// same one, and take turns.
///
/// `System.in` reads 8192 bytes ahead, as in the JDK, and gives those to
/// whoever asks first: a second `Scanner` of it does not see what the first
/// has read.
#[derive(Clone)]
pub struct InputStream(Rc<RefCell<State>>);

struct State {
    /// A `FileInputStream`, which does not read ahead.
    file: bool,
    /// `None` once the stream is closed.
    from: Option<Box<dyn Read>>,
    /// What was read ahead, and how much of it is given already.
    ahead: Vec<u8>,
    given: usize,
    /// The last read gave less than it was asked for: a file is at its end,
    /// and a terminal has nothing more for now.
    short: bool,
    /// All of it was asked for once.
    all: bool,
}

const AHEAD: usize = 8192;

impl State {
    fn is_empty(&self) -> bool {
        self.given == self.ahead.len()
    }

    /// Reads into `to` what one call gives, 0 at the end.
    fn read(&mut self, to: &mut [u8]) -> Result<usize, Throwable> {
        let closed = || match self.file {
            true => Throwable::new("java.io.IOException", "Stream Closed"),
            false => stream_closed(),
        };
        let from = self.from.as_mut().ok_or_else(closed)?;
        let n = loop {
            match from.read(to) {
                Ok(n) => break n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(io_error(&e)),
            }
        };
        self.short = n < to.len();
        Ok(n)
    }

    /// Reads ahead; nothing at the end.
    fn fill(&mut self) -> Result<(), Throwable> {
        let mut ahead = std::mem::take(&mut self.ahead);
        ahead.resize(AHEAD, 0);
        let n = self.read(&mut ahead);
        ahead.truncate(*n.as_ref().unwrap_or(&0));
        (self.ahead, self.given) = (ahead, 0);
        n.map(|_| ())
    }

    fn more(&self) -> bool {
        self.from.is_some() && (!self.is_empty() || !self.short)
    }
}

impl InputStream {
    pub(crate) fn over(from: impl Read + 'static) -> InputStream {
        InputStream::made(from, false)
    }

    pub(super) fn of_file(file: std::fs::File) -> InputStream {
        InputStream::made(file, true)
    }

    fn made(from: impl Read + 'static, file: bool) -> InputStream {
        InputStream(Rc::new(RefCell::new(State {
            file,
            from: Some(Box::new(from)),
            ahead: Vec::new(),
            given: 0,
            short: false,
            all: false,
        })))
    }

    /// `s == other`: the same stream.
    pub fn same(&self, other: &InputStream) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// `s.read()`: the next byte, 0 to 255, or -1 at the end.
    pub fn read(&self) -> Result<i32, Throwable> {
        let mut byte = [0];
        Ok(match self.fetch(&mut byte)? {
            0 => -1,
            _ => byte[0].into(),
        })
    }

    /// `s.read(bytes)`: how many bytes it put at the start of the array, or
    /// -1 at the end.
    pub fn read_into(&self, bytes: &Array<i8>) -> Result<i32, Throwable> {
        let mut to = vec![0; bytes.length() as usize];
        let n = self.fetch(&mut to)?;
        bytes.with(|bytes| {
            for (byte, new) in bytes.iter_mut().zip(&to[..n]) {
                *byte = *new as i8;
            }
        });
        Ok(if n == 0 && !to.is_empty() {
            -1
        } else {
            n as i32
        })
    }

    /// `s.readAllBytes()`: the rest.
    pub fn read_all_bytes(&self) -> Result<Array<i8>, Throwable> {
        {
            let state = &mut *self.0.borrow_mut();
            if state.file && state.from.is_none() && !state.all {
                // The JDK first asks the system how long the file is.
                return Err(Throwable::new("java.io.IOException", "Bad file descriptor"));
            }
            state.all = true;
        }
        let (mut all, mut part) = (Vec::new(), vec![0; AHEAD]);
        loop {
            match self.fetch(&mut part)? {
                0 => return Ok(all.into()),
                n => all.extend(part[..n].iter().map(|b| *b as i8)),
            }
        }
    }

    /// `s.close()`. A `Scanner` or a reader that is closed closes it too.
    pub fn close(&self) -> Result<(), Throwable> {
        let state = &mut *self.0.borrow_mut();
        state.from = None;
        state.ahead.clear();
        state.given = 0;
        Ok(())
    }

    /// Fills `to` as far as that takes no waiting once there is something:
    /// how many bytes it has, 0 at the end.
    pub(super) fn fetch(&self, to: &mut [u8]) -> Result<usize, Throwable> {
        let state = &mut *self.0.borrow_mut();
        if state.file && state.is_empty() {
            return match to.is_empty() {
                true => Ok(0),
                false => state.read(to),
            };
        }
        if state.from.is_none() {
            return Err(stream_closed());
        }
        let mut n = 0;
        while n < to.len() {
            let rest = &mut to[n..];
            let got = if state.is_empty() && rest.len() >= AHEAD {
                state.read(rest)?
            } else {
                if state.is_empty() {
                    state.fill()?;
                }
                let ahead = &state.ahead[state.given..];
                let got = ahead.len().min(rest.len());
                rest[..got].copy_from_slice(&ahead[..got]);
                state.given += got;
                got
            };
            n += got;
            if got == 0 || !state.more() {
                break;
            }
        }
        Ok(n)
    }

    /// Whether there may be more without waiting.
    pub(super) fn more(&self) -> bool {
        self.0.borrow().more()
    }

    /// Whether there is more, which it waits for.
    pub(super) fn wait(&self) -> bool {
        let state = &mut *self.0.borrow_mut();
        if state.is_empty() {
            _ = state.fill();
        }
        !state.is_empty()
    }
}

identity_object!(InputStream, |s: &InputStream| match s.0.borrow().file {
    true => "java.io.FileInputStream",
    false => "java.io.BufferedInputStream",
});
