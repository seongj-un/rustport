//! `java.io.PrintStream`: `System.out` and `System.err`.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use super::exceptions::null_pointer_message;
use super::format::format_to;
use super::object::identity_object;
use super::{Array, JString, Throwable, V, Value, string_of, throw, utf8};

/// A Java `PrintStream`. Copies are the same one.
///
/// The text goes out as UTF-8 and at once: a question without a newline is
/// there before the program waits for the answer. The first half of a
/// surrogate pair waits for the second, so that `print(char)` can write an
/// emoji in two calls; an unpaired surrogate is `?`. An error, such as a
/// closed stdout, is only seen in [`check_error`](PrintStream::check_error).
#[derive(Clone)]
pub struct PrintStream(Rc<RefCell<State>>);

struct State {
    to: Box<dyn Write>,
    /// The bytes of `write(int)`, which wait for a newline, for text or for
    /// a `flush()`. What is still here at the end of the program is lost.
    waiting: Vec<u8>,
    half: Option<u16>,
    closed: bool,
    failed: bool,
}

/// How many bytes of `write(int)` wait.
const WAITING: usize = 128;

impl State {
    fn text(&mut self, text: &JString) {
        if self.closed {
            self.failed = true;
            return;
        }
        let before = self.waiting.len();
        match text.ascii() {
            Some(ascii) if self.half.is_none() => {
                self.waiting.extend_from_slice(ascii.as_bytes());
            }
            _ => utf8::encode(&text.units(), &mut self.half, &mut self.waiting),
        }
        if self.waiting.len() > before {
            self.send();
        }
    }

    fn send(&mut self) {
        let sent = self.to.write_all(&self.waiting);
        self.failed |= sent.and_then(|()| self.to.flush()).is_err();
        self.waiting.clear();
    }
}

/// A `char[]` argument that may be `null`: an `Array<u16>`, or an `Option`
/// of one.
pub trait Chars {
    /// The characters, `None` for `null`.
    fn chars(&self) -> Option<JString>;
}

impl Chars for Array<u16> {
    fn chars(&self) -> Option<JString> {
        Some(JString::from_char_array(self))
    }
}

impl<T: Chars> Chars for Option<T> {
    fn chars(&self) -> Option<JString> {
        self.as_ref().and_then(Chars::chars)
    }
}

impl PrintStream {
    pub(crate) fn over(to: impl Write + 'static) -> PrintStream {
        PrintStream(Rc::new(RefCell::new(State {
            to: Box::new(to),
            waiting: Vec::new(),
            half: None,
            closed: false,
            failed: false,
        })))
    }

    /// `p == other`: the same stream.
    pub fn same(&self, other: &PrintStream) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// `p.print(x)`, but for a `char[]`.
    pub fn print<T: Value + ?Sized>(&self, x: &T) {
        let text = string_of(x);
        self.0.borrow_mut().text(&text);
    }

    /// `p.println(x)`, but for a `char[]`; `p.println()` is `p.println("")`.
    pub fn println<T: Value + ?Sized>(&self, x: &T) {
        let line = string_of(x).concat("\n");
        self.0.borrow_mut().text(&line);
    }

    /// `p.print(chars)` for a `char[]`. (One in an `Object` is printed as
    /// any other object.)
    pub fn print_chars(&self, chars: &impl Chars) {
        self.chars(chars, "");
    }

    /// `p.println(chars)` for a `char[]`, as [`print_chars`](Self::print_chars).
    pub fn println_chars(&self, chars: &impl Chars) {
        self.chars(chars, "\n");
    }

    fn chars(&self, chars: &impl Chars, end: &str) {
        // A closed stream does not look at them.
        let null = "Cannot read the array length because \"cbuf\" is null";
        let text = match chars.chars() {
            Some(text) => text.concat(end),
            None if self.0.borrow().closed => end.into(),
            None => throw(null_pointer_message(null)),
        };
        self.0.borrow_mut().text(&text);
    }

    /// `p.printf(format, args)`, `p.format(format, args)`:
    /// `p.printf("%d%n", &jvm::values!(n))?`. What comes before a
    /// conversion that throws is out already.
    pub fn printf(&self, format: impl Into<JString>, args: &[V]) -> Result<(), Throwable> {
        if self.0.borrow().closed {
            // Not even a wrong format is found then.
            self.0.borrow_mut().failed = true;
            return Ok(());
        }
        format_to(&mut |piece| self.0.borrow_mut().text(piece), format, args)
    }

    /// `p.append(x)` for a text or a `char`.
    pub fn append<T: Value + ?Sized>(&self, x: &T) -> &PrintStream {
        self.print(x);
        self
    }

    /// `p.write(b)`: the low 8 bits, as one byte. It is out with the next
    /// text, a newline or a `flush()`.
    pub fn write(&self, b: i32) {
        let state = &mut *self.0.borrow_mut();
        if state.closed {
            state.failed = true;
            return;
        }
        if state.waiting.len() == WAITING {
            state.send();
        }
        state.waiting.push(b as u8);
        if b == 0x0A {
            state.send();
        }
    }

    /// `p.flush()`: what `write(int)` has left is out. The half of a pair
    /// still waits.
    pub fn flush(&self) {
        let state = &mut *self.0.borrow_mut();
        match state.closed {
            true => state.failed = true,
            false => state.send(),
        }
    }

    /// `p.close()`: what is printed later is lost.
    pub fn close(&self) {
        let state = &mut *self.0.borrow_mut();
        if !state.closed {
            if state.half.take().is_some() {
                state.waiting.push(b'?');
            }
            state.send();
            state.closed = true;
        }
    }

    /// `p.checkError()`: whether something could not be written.
    pub fn check_error(&self) -> bool {
        let state = &mut *self.0.borrow_mut();
        if !state.closed {
            state.send();
        }
        state.failed
    }
}

identity_object!(PrintStream, |_| "java.io.PrintStream");
