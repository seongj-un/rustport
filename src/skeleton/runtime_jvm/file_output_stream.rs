//! `java.io.FileOutputStream`.

use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::rc::Rc;

use super::exceptions::io_error;
use super::output_stream::{Sink, part};
use super::{Array, FileName, OutputStream, Throwable, disk};

/// The constructors of `java.io.FileOutputStream`, which give an
/// [`OutputStream`]. What is written is in the file at once.
pub struct FileOutputStream;

impl FileOutputStream {
    /// `new FileOutputStream(name)` for a string or a `File`. It makes the
    /// file, or empties it; `FileNotFoundException` when it cannot.
    pub fn open(name: impl FileName) -> Result<OutputStream, Throwable> {
        FileOutputStream::open_with(name, false)
    }

    /// `new FileOutputStream(name, append)`: with `true` it writes behind
    /// what the file has.
    pub fn open_with(name: impl FileName, append: bool) -> Result<OutputStream, Throwable> {
        let file = disk::open_stream(&name.file().get_path(), &disk::to_write(append))?;
        Ok(FileOutputStream::over(file))
    }

    pub(super) fn over(file: File) -> OutputStream {
        OutputStream(Rc::new(Out(RefCell::new(Some(file)))))
    }
}

/// `None` once it is closed.
struct Out(RefCell<Option<File>>);

impl Sink for Out {
    fn class_name(&self) -> &'static str {
        "java.io.FileOutputStream"
    }

    fn bytes(&self, bytes: &[u8]) -> Result<(), Throwable> {
        if bytes.is_empty() {
            return Ok(());
        }
        match &mut *self.0.borrow_mut() {
            Some(file) => file.write_all(bytes).map_err(|e| io_error(&e)),
            None => Err(Throwable::new("java.io.IOException", "Stream Closed")),
        }
    }

    fn part(&self, bytes: &Array<i8>, from: i32, length: i32) -> Result<(), Throwable> {
        let outside = || Throwable::without_message("java.lang.IndexOutOfBoundsException");
        self.bytes(&part(bytes, from, length).ok_or_else(outside)?)
    }

    fn flush(&self) -> Result<(), Throwable> {
        Ok(())
    }

    fn close(&self) -> Result<(), Throwable> {
        self.0.take();
        Ok(())
    }
}
