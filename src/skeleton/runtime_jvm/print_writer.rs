//! `java.io.PrintWriter`.

use std::cell::RefCell;
use std::rc::Rc;

use super::exceptions::null_pointer_message;
use super::format::format_apart;
use super::object::identity_object;
use super::writer::Target;
use super::{
    Array, BufferedWriter, Chars, FileName, FileOutputStream, JString, OutputStream,
    OutputStreamWriter, PrintStream, StringWriter, Throwable, V, Value, Writer, string_of, throw,
};

/// A Java `PrintWriter`. Copies are the same one.
///
/// It throws no `IOException`: an error is only seen in
/// [`check_error`](PrintWriter::check_error). What it was given waits as in
/// a [`Writer`] and is lost without a `flush()` or a `close()`, also when it
/// writes to `System.out`.
#[derive(Clone)]
pub struct PrintWriter(Rc<RefCell<State>>);

pub(super) struct State {
    /// `None` once it is closed.
    to: Option<Writer>,
    /// The stream it was made for.
    stream: Option<OutputStream>,
    /// `println` and `printf` flush it.
    auto_flush: bool,
    failed: bool,
}

/// What a [`PrintWriter`] is made for: a `Writer` or an `OutputStream` of
/// any kind.
pub enum PrintTarget {
    Writer(Writer),
    Stream(OutputStream),
}

macro_rules! print_targets {
    ($($kind:ident: $($t:ty),*;)*) => {$($(
        impl From<$t> for PrintTarget {
            fn from(to: $t) -> PrintTarget {
                PrintTarget::$kind(to.into())
            }
        }
    )*)*};
}

print_targets! {
    Writer: Writer, BufferedWriter, StringWriter, PrintWriter;
    Stream: OutputStream, PrintStream;
}

impl State {
    /// What fails here is only remembered, but not a wrong argument.
    fn run(
        &mut self,
        body: impl FnOnce(&dyn Target) -> Result<(), Throwable>,
    ) -> Result<(), Throwable> {
        let done = match &self.to {
            Some(to) => body(&*to.0),
            None => {
                self.failed = true;
                return Ok(());
            }
        };
        match done {
            Err(e) if e.is_instance("java.io.IOException") => self.failed = true,
            other => return other,
        }
        Ok(())
    }

    fn write(&mut self, body: impl FnOnce(&dyn Target) -> Result<(), Throwable>) {
        // Whole texts are right arguments.
        _ = self.run(body);
    }

    fn end_line(&mut self) {
        let auto_flush = self.auto_flush;
        self.write(|to| {
            to.text(&"\n".into())?;
            match auto_flush {
                true => to.flush(),
                false => Ok(()),
            }
        });
    }

    fn close(&mut self) {
        if let Some(to) = self.to.take() {
            self.failed |= to.close().is_err();
        }
    }

    fn error(&mut self) -> bool {
        if self.to.is_some() {
            self.write(|to| to.flush());
        }
        let below = self.to.as_ref().and_then(|to| to.0.check_error());
        let below = below.or_else(|| self.stream.as_ref()?.0.check_error());
        below.unwrap_or(self.failed)
    }
}

impl PrintWriter {
    /// `new PrintWriter(to)` for a `Writer` or an `OutputStream`.
    pub fn new(to: impl Into<PrintTarget>) -> PrintWriter {
        PrintWriter::with_flush(to, false)
    }

    /// `new PrintWriter(to, auto_flush)`: with `true`, `println` and
    /// `printf` flush it.
    pub fn with_flush(to: impl Into<PrintTarget>, auto_flush: bool) -> PrintWriter {
        let (to, stream) = match to.into() {
            PrintTarget::Writer(to) => (to, None),
            PrintTarget::Stream(to) => {
                let writer = OutputStreamWriter::new(to.clone());
                (BufferedWriter::new(writer).into(), Some(to))
            }
        };
        PrintWriter(Rc::new(RefCell::new(State {
            to: Some(to),
            stream,
            auto_flush,
            failed: false,
        })))
    }

    /// `new PrintWriter(name)` for a string or a `File`. It makes the file,
    /// or empties it; `FileNotFoundException` when it cannot.
    pub fn rt_open(name: impl FileName) -> Result<PrintWriter, Throwable> {
        let to = OutputStreamWriter::new(FileOutputStream::rt_open(name)?);
        Ok(PrintWriter::new(BufferedWriter::new(to)))
    }

    /// `w == other`: the same writer.
    pub fn same(&self, other: &PrintWriter) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// `w.print(x)`, but for a `char[]`.
    pub fn print<T: Value + ?Sized>(&self, x: &T) {
        let x = x.to_value_v();
        let text = match x {
            V::Char(_) => x,
            _ => V::Str(string_of(&x)),
        };
        self.0.borrow_mut().write(|to| to.append(&text));
    }

    /// `w.println(x)`, but for a `char[]`; `w.println()` is `w.println("")`.
    pub fn println<T: Value + ?Sized>(&self, x: &T) {
        self.print(x);
        self.0.borrow_mut().end_line();
    }

    /// `w.print(chars)` for a `char[]`.
    pub fn print_chars(&self, chars: &impl Chars) {
        let null = "Cannot read the array length because \"buf\" is null";
        let text = chars.chars();
        let text = text.unwrap_or_else(|| throw(null_pointer_message(null)));
        self.0.borrow_mut().write(|to| to.units(&text.units()));
    }

    /// `w.println(chars)` for a `char[]`.
    pub fn println_chars(&self, chars: &impl Chars) {
        self.print_chars(chars);
        self.0.borrow_mut().end_line();
    }

    /// `w.printf(format, args)`, `w.format(format, args)`:
    /// `w.printf("%d%n", &jvm::values!(n))?`.
    pub fn printf(&self, format: impl Into<JString>, args: &[V]) -> Result<(), Throwable> {
        if self.0.borrow().to.is_none() {
            // Not even a wrong format is found then.
            self.0.borrow_mut().failed = true;
            return Ok(());
        }
        // The spaces go one by one, which a writer that is never closed
        // shows.
        let write = |text: &JString| self.0.borrow_mut().write(|to| to.text(text));
        let space = JString::new(" ");
        let write = &mut |before, text: &JString, after| {
            (0..before).for_each(|_| write(&space));
            write(text);
            (0..after).for_each(|_| write(&space));
        };
        format_apart(write, &format.into(), args)?;
        if self.0.borrow().auto_flush {
            self.flush();
        }
        Ok(())
    }

    /// `w.append(x)` for a text or a `char`.
    pub fn append<T: Value + ?Sized>(&self, x: &T) -> &PrintWriter {
        self.print(x);
        self
    }

    /// `w.write(c)` for an `int`: the `char` of its low 16 bits.
    pub fn write(&self, c: i32) {
        self.0.borrow_mut().write(|to| to.unit(c as u16));
    }

    /// `w.write(text)` for a `String`.
    pub fn write_text(&self, text: impl Into<JString>) {
        self.0.borrow_mut().write(|to| to.text(&text.into()));
    }

    /// `w.write(text, from, length)`: `IndexOutOfBoundsException` when the
    /// text has no such part.
    pub fn write_part(
        &self,
        text: impl Into<JString>,
        from: i32,
        length: i32,
    ) -> Result<(), Throwable> {
        let text = text.into();
        self.0.borrow_mut().run(|to| to.part(&text, from, length))
    }

    /// `w.write(chars)` for a `char[]`.
    pub fn write_chars(&self, chars: &Array<u16>) {
        self.0.borrow_mut().write(|to| to.units(&chars.to_vec()));
    }

    /// `w.flush()`.
    pub fn flush(&self) {
        self.0.borrow_mut().write(|to| to.flush());
    }

    /// `w.close()`: what is printed later is lost.
    pub fn close(&self) {
        self.0.borrow_mut().close();
    }

    /// `w.checkError()`, which flushes it: whether something could not be
    /// written.
    pub fn check_error(&self) -> bool {
        self.0.borrow_mut().error()
    }
}

/// Where a `PrintWriter` is a `Writer`.
impl Target for RefCell<State> {
    fn class_name(&self) -> &'static str {
        "java.io.PrintWriter"
    }

    fn units(&self, units: &[u16]) -> Result<(), Throwable> {
        self.borrow_mut().run(|to| to.units(units))
    }

    fn unit(&self, unit: u16) -> Result<(), Throwable> {
        self.borrow_mut().run(|to| to.unit(unit))
    }

    fn part(&self, text: &JString, from: i32, length: i32) -> Result<(), Throwable> {
        self.borrow_mut().run(|to| to.part(text, from, length))
    }

    fn flush(&self) -> Result<(), Throwable> {
        self.borrow_mut().run(|to| to.flush())
    }

    fn close(&self) -> Result<(), Throwable> {
        self.borrow_mut().close();
        Ok(())
    }

    fn check_error(&self) -> Option<bool> {
        Some(self.borrow_mut().error())
    }
}

impl From<PrintWriter> for Writer {
    fn from(w: PrintWriter) -> Writer {
        Writer(w.0)
    }
}

identity_object!(PrintWriter, |_| "java.io.PrintWriter");
