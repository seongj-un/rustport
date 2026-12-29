//! `java.io.InputStreamReader`.

use std::cell::RefCell;
use std::rc::Rc;

use super::exceptions::stream_closed;
use super::reader::Source;
use super::{InputStream, Reader, Throwable, utf8};

/// The constructors of `java.io.InputStreamReader`, which give a [`Reader`]
/// of UTF-8. What is not UTF-8 is read as U+FFFD, as in the JDK.
pub struct InputStreamReader;

impl InputStreamReader {
    /// `new InputStreamReader(from)`, also with the charset UTF-8.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(from: InputStream) -> Reader {
        InputStreamReader::made(from, "java.io.InputStreamReader", false)
    }

    /// One with this name of its class. A `strict` one has a
    /// `MalformedInputException` for what is not UTF-8.
    pub(crate) fn made(from: InputStream, class: &'static str, strict: bool) -> Reader {
        Reader(Rc::new(Decoder {
            from,
            class,
            strict,
            is_channel: false,
            state: RefCell::default(),
        }))
    }

    /// A strict one over the channel of a file, which never waits: it reads
    /// on to the end of the file before it gives less than it is asked for.
    pub(super) fn of_channel(from: InputStream) -> Reader {
        Reader(Rc::new(Decoder {
            from,
            class: "sun.nio.cs.StreamDecoder",
            strict: true,
            is_channel: true,
            state: RefCell::default(),
        }))
    }
}

struct Decoder {
    from: InputStream,
    class: &'static str,
    strict: bool,
    is_channel: bool,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    /// The bytes that are read and not yet decoded are those from `at` on.
    bytes: Vec<u8>,
    at: usize,
    /// One `char` is read as two, for a pair: this is the second.
    second: Option<u16>,
    /// The end was in the middle of a character, and that was an exception.
    broken: bool,
    closed: bool,
}

/// How many bytes it asks for at once.
const BYTES: usize = 8192;

impl Decoder {
    /// Adds units to the `had` in `to` until there are `most`, as long as
    /// that takes no waiting once there is one.
    fn decode(&self, state: &mut State, to: &mut Vec<u16>, most: usize) -> Result<(), Throwable> {
        let had = to.len();
        let mut last = false;
        if state.broken {
            let message = "Current state = CODING_END, new state = CODING";
            return Err(Throwable::new("java.lang.IllegalStateException", message));
        }
        loop {
            let got = utf8::decode(&state.bytes[state.at..], last, self.strict, to, most);
            state.at += got.bytes;
            if let Some(length) = got.bad {
                state.broken = last;
                return Err(utf8::malformed(length));
            }
            let left = state.bytes.len() - state.at;
            // A character that does not fit any more is whole.
            let full = to.len() == most || left >= 4;
            if full || last || (to.len() > had && !self.has_more()) {
                return Ok(());
            }
            state.bytes.drain(..state.at);
            state.at = 0;
            state.bytes.resize(BYTES, 0);
            let read = self.from.fetch(&mut state.bytes[left..]);
            state.bytes.truncate(left + *read.as_ref().unwrap_or(&0));
            if read? == 0 {
                if to.len() > had && !self.is_channel {
                    return Ok(());
                }
                last = true;
            }
        }
    }
}

impl Source for Decoder {
    fn class_name(&self) -> &'static str {
        self.class
    }

    fn fetch(&self, to: &mut Vec<u16>, most: usize) -> Result<(), Throwable> {
        let state = &mut *self.state.borrow_mut();
        if state.closed {
            return Err(stream_closed());
        }
        let end = to.len() + most;
        if most > 0 {
            to.extend(state.second.take());
        }
        if to.len() == end || (to.len() > end - most && !self.ready_now(state)) {
            return Ok(());
        }
        if to.len() + 1 < end {
            return self.decode(state, to, end);
        }
        let mut pair = Vec::new();
        self.decode(state, &mut pair, 2)?;
        to.extend(pair.first());
        state.second = pair.get(1).copied();
        Ok(())
    }

    /// The second half of what the last one read is there also after
    /// `close()`.
    fn next(&self) -> Result<Option<u16>, Throwable> {
        if let Some(second) = self.state.borrow_mut().second.take() {
            return Ok(Some(second));
        }
        let mut unit = Vec::new();
        self.fetch(&mut unit, 1)?;
        Ok(unit.first().copied())
    }

    fn more(&self) -> bool {
        let state = self.state.borrow();
        state.second.is_some() || self.ready_now(&state)
    }

    fn ready(&self) -> Result<bool, Throwable> {
        let state = self.state.borrow();
        if state.closed {
            return Err(stream_closed());
        }
        let has = state.second.is_some() || state.at < state.bytes.len();
        Ok(has || self.from.wait())
    }

    fn close(&self) -> Result<(), Throwable> {
        self.state.borrow_mut().closed = true;
        self.from.close()
    }
}

impl Decoder {
    /// Whether the next bytes come without waiting for them.
    fn has_more(&self) -> bool {
        self.is_channel || self.from.more()
    }

    fn ready_now(&self, state: &State) -> bool {
        state.at < state.bytes.len() || self.has_more()
    }
}
