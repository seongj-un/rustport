//! `java.io.PrintStream`: `System.out` and `System.err`.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use super::exceptions::null_pointer_message;
use super::format::format_to;
use super::object::identity_object;
use super::output_stream::{Sink, part};
use super::system::arraycopy;
use super::{Array, JString, Throwable, V, Value, string_of, throw, utf8};

/// A Java `PrintStream`. Copies are the same one.
///
/// The text goes out as UTF-8 and at once: a question without a newline is
/// there before the program waits for the answer. The first half of a
/// surrogate pair waits for the second, so that `print(char)` can write an
/// emoji in two calls; an unpaired surrogate is `?`. An error, such as a
/// closed stdout, is only seen in [`check_error`](PrintStream::check_error).
#[derive(Clone)]
pub struct PrintStream(pub(super) Rc<RefCell<State>>);

pub(super) struct State {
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

    fn byte(&mut self, b: u8) {
        if self.closed {
            self.failed = true;
            return;
        }
        if self.waiting.len() == WAITING {
            self.send();
        }
        self.waiting.push(b);
        if b == 0x0A {
            self.send();
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        match self.closed {
            true => self.failed = true,
            false => {
                self.waiting.extend_from_slice(bytes);
                self.send();
            }
        }
    }

    fn part(&mut self, bytes: &Array<i8>, from: i32, length: i32) -> Result<(), Throwable> {
        if self.closed {
            self.failed = true;
            return Ok(());
        }
        let Some(bytes) = part(bytes, from, length) else {
            // A short one is copied to those that wait, before a long one
            // they are sent.
            match length < WAITING as i32 {
                true => arraycopy(bytes, from, &Array::new(WAITING as i32)?, 0, length)?,
                false => self.send(),
            }
            let class = "java.lang.IndexOutOfBoundsException";
            return Err(Throwable::without_message(class));
        };
        self.bytes(&bytes);
        Ok(())
    }

    fn flush(&mut self) {
        match self.closed {
            true => self.failed = true,
            false => self.send(),
        }
    }

    fn close(&mut self) {
        if !self.closed {
            if self.half.take().is_some() {
                self.waiting.push(b'?');
            }
            self.send();
            self.closed = true;
        }
    }

    fn error(&mut self) -> bool {
        if !self.closed {
            self.send();
        }
        self.failed
    }
}

/// Where a `PrintStream` is an `OutputStream`: nothing of it throws.
impl Sink for RefCell<State> {
    fn class_name(&self) -> &'static str {
        "java.io.PrintStream"
    }

    fn byte(&self, b: u8) -> Result<(), Throwable> {
        self.borrow_mut().byte(b);
        Ok(())
    }

    fn bytes(&self, bytes: &[u8]) -> Result<(), Throwable> {
        self.borrow_mut().bytes(bytes);
        Ok(())
    }

    fn part(&self, bytes: &Array<i8>, from: i32, length: i32) -> Result<(), Throwable> {
        self.borrow_mut().part(bytes, from, length)
    }

    fn flush(&self) -> Result<(), Throwable> {
        self.borrow_mut().flush();
        Ok(())
    }

    fn close(&self) -> Result<(), Throwable> {
        self.borrow_mut().close();
        Ok(())
    }

    fn check_error(&self) -> Option<bool> {
        Some(self.borrow_mut().error())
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
        self.0.borrow_mut().byte(b as u8);
    }

    /// `p.write(bytes)`, which is out at once.
    pub fn write_bytes(&self, bytes: &Array<i8>) -> Result<(), Throwable> {
        self.write_part(bytes, 0, bytes.length())
    }

    /// `p.write(bytes, from, length)`: `IndexOutOfBoundsException` when the
    /// array has no such part.
    pub fn write_part(&self, bytes: &Array<i8>, from: i32, length: i32) -> Result<(), Throwable> {
        self.0.borrow_mut().part(bytes, from, length)
    }

    /// `p.flush()`: what `write(int)` has left is out. The half of a pair
    /// still waits.
    pub fn flush(&self) {
        self.0.borrow_mut().flush();
    }

    /// `p.close()`: what is printed later is lost.
    pub fn close(&self) {
        self.0.borrow_mut().close();
    }

    /// `p.checkError()`: whether something could not be written.
    pub fn check_error(&self) -> bool {
        self.0.borrow_mut().error()
    }
}

identity_object!(PrintStream, |_| "java.io.PrintStream");
