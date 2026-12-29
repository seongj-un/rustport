//! `java.io.OutputStreamWriter`.

use std::cell::RefCell;
use std::rc::Rc;

use super::exceptions::stream_closed;
use super::writer::{Target, part};
use super::{JString, OutputStream, Throwable, Writer, character, utf8};

/// The constructors of `java.io.OutputStreamWriter`, which give a [`Writer`]
/// of UTF-8. An unpaired surrogate is `?`, as in the JDK.
pub struct OutputStreamWriter;

impl OutputStreamWriter {
    /// `new OutputStreamWriter(to)`, also with the charset UTF-8.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(to: impl Into<OutputStream>) -> Writer {
        OutputStreamWriter::made(to.into(), "java.io.OutputStreamWriter", false)
    }

    /// One with this name of its class. A `strict` one has a
    /// `MalformedInputException` for an unpaired surrogate.
    pub(super) fn made(to: OutputStream, class: &'static str, strict: bool) -> Writer {
        Writer(Rc::new(Encoder {
            to,
            class,
            strict,
            state: RefCell::new(State {
                waiting: Vec::new(),
                room: 512,
                half: None,
                closed: false,
            }),
        }))
    }
}

struct Encoder {
    to: OutputStream,
    class: &'static str,
    strict: bool,
    state: RefCell<State>,
}

struct State {
    /// The bytes that are not out yet, and how many may wait.
    waiting: Vec<u8>,
    room: usize,
    /// The first half of a surrogate pair waits for the second.
    half: Option<u16>,
    closed: bool,
}

/// How many bytes wait at most.
const MOST: usize = 8192;

impl Encoder {
    fn send(&self, state: &mut State) -> Result<(), Throwable> {
        if state.waiting.is_empty() {
            return Ok(());
        }
        let sent = self.to.0.bytes(&state.waiting);
        state.waiting.clear();
        sent
    }

    fn encode(&self, state: &mut State, units: &[u16]) -> Result<(), Throwable> {
        let mut half = state.half;
        let done = utf8::encode_to(units, &mut half, self.strict, |c| {
            if state.waiting.len() + c.len() > state.room {
                self.send(state)?;
            }
            state.waiting.extend_from_slice(c);
            Ok(())
        });
        state.half = half;
        done
    }

    fn end(&self, state: &mut State) -> Result<(), Throwable> {
        if state.half.take().is_some() {
            if self.strict {
                return Err(utf8::malformed(1));
            }
            state.waiting.push(b'?');
        }
        self.send(state)?;
        self.to.flush()
    }
}

impl Target for Encoder {
    fn class_name(&self) -> &'static str {
        self.class
    }

    fn units(&self, units: &[u16]) -> Result<(), Throwable> {
        let state = &mut *self.state.borrow_mut();
        if state.closed {
            return Err(stream_closed());
        }
        // What a half that waits comes to is worked out first.
        let whole = |c: &u16| !character::is_high_surrogate(*c);
        let first = match state.half {
            Some(_) => units.iter().position(whole).map_or(units.len(), |i| i + 1),
            None => 0,
        };
        let (first, rest) = units.split_at(first);
        self.encode(state, first)?;
        // A long text gets more room, for which the rest has to go.
        let room = (3 * rest.len()).min(MOST);
        if room > state.room {
            self.send(state)?;
            state.room = room;
        }
        self.encode(state, rest)
    }

    fn part(&self, text: &JString, from: i32, length: i32) -> Result<(), Throwable> {
        if length < 0 {
            let class = "java.lang.IndexOutOfBoundsException";
            return Err(Throwable::without_message(class));
        }
        let class = "java.lang.StringIndexOutOfBoundsException";
        self.units(&part(text, from, length, class)?.units())
    }

    fn flush(&self) -> Result<(), Throwable> {
        let state = &mut *self.state.borrow_mut();
        if state.closed {
            return Err(stream_closed());
        }
        self.send(state)?;
        self.to.flush()
    }

    fn close(&self) -> Result<(), Throwable> {
        let state = &mut *self.state.borrow_mut();
        if state.closed {
            return Ok(());
        }
        state.closed = true;
        both(self.end(state), self.to.close())
    }
}

/// What a `close()` gives that went on after the first of two failed.
pub(super) fn both(
    first: Result<(), Throwable>,
    second: Result<(), Throwable>,
) -> Result<(), Throwable> {
    match (&first, &second) {
        (Err(first), Err(second)) => first.add_suppressed(second)?,
        (Ok(()), _) => return second,
        _ => {}
    }
    first
}
