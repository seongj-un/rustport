//! Go's `io`: the `Reader` and `Writer` interfaces, `io.EOF`, `ReadAll`
//! and `WriteString`.

use std::cell::RefCell;
use std::rc::Rc;

use super::errors::{self, Error};

/// `io.Reader`: `Read(p []byte) (n int, err error)`. A reader gives its
/// data first and `io.EOF` once it has none left.
pub trait Reader {
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<Error>);
}

/// `io.Writer`: `Write(p []byte) (n int, err error)`.
pub trait Writer {
    fn write(&mut self, p: &[u8]) -> (usize, Option<Error>);

    /// `io.StringWriter`.
    fn write_string(&mut self, s: &str) -> (usize, Option<Error>) {
        self.write(s.as_bytes())
    }
}

impl<R: Reader + ?Sized> Reader for &mut R {
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<Error>) {
        (**self).read(p)
    }
}

impl<R: Reader + ?Sized> Reader for Box<R> {
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<Error>) {
        (**self).read(p)
    }
}

impl<W: Writer + ?Sized> Writer for &mut W {
    fn write(&mut self, p: &[u8]) -> (usize, Option<Error>) {
        (**self).write(p)
    }
    fn write_string(&mut self, s: &str) -> (usize, Option<Error>) {
        (**self).write_string(s)
    }
}

impl<W: Writer + ?Sized> Writer for Box<W> {
    fn write(&mut self, p: &[u8]) -> (usize, Option<Error>) {
        (**self).write(p)
    }
    fn write_string(&mut self, s: &str) -> (usize, Option<Error>) {
        (**self).write_string(s)
    }
}

/// A writer the program keeps using after it gives it away:
/// `fs.SetOutput(&b)` with a `strings.Builder` read afterwards is
/// `fs.set_output(Rc::clone(&b))` on an `Rc<RefCell<go::strings::Builder>>`.
impl<W: Writer + ?Sized> Writer for Rc<RefCell<W>> {
    fn write(&mut self, p: &[u8]) -> (usize, Option<Error>) {
        self.borrow_mut().write(p)
    }
    fn write_string(&mut self, s: &str) -> (usize, Option<Error>) {
        self.borrow_mut().write_string(s)
    }
}

/// `io.EOF`.
pub fn eof() -> Error {
    errors::sentinel("io.EOF", "EOF")
}

/// `io.ErrUnexpectedEOF`.
pub fn err_unexpected_eof() -> Error {
    errors::sentinel("io.ErrUnexpectedEOF", "unexpected EOF")
}

/// `io.ReadAll(r)`: everything up to `io.EOF`, which is not an error.
pub fn read_all(r: &mut dyn Reader) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 512];
    loop {
        let (n, err) = r.read(&mut buf);
        out.extend_from_slice(&buf[..n.min(buf.len())]);
        match err {
            Some(e) if errors::is(&e, &eof()) => return Ok(out),
            Some(e) => return Err(e),
            None => {}
        }
        if buf.len() < 64 * 1024 && out.len() >= buf.len() {
            buf.resize(buf.len() * 2, 0);
        }
    }
}

/// `io.WriteString(w, s)`.
pub fn write_string(w: &mut dyn Writer, s: &str) -> (usize, Option<Error>) {
    w.write_string(s)
}
