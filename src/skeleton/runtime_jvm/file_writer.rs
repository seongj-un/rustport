//! `java.io.FileWriter`.

use super::{FileName, FileOutputStream, OutputStreamWriter, Throwable, Writer};

/// The constructors of `java.io.FileWriter`, which give a [`Writer`] of
/// UTF-8.
pub struct FileWriter;

impl FileWriter {
    /// `new FileWriter(name)` for a string or a `File`. It makes the file,
    /// or empties it; `FileNotFoundException` when it cannot.
    pub fn open(name: impl FileName) -> Result<Writer, Throwable> {
        FileWriter::open_with(name, false)
    }

    /// `new FileWriter(name, append)`: with `true` it writes behind what the
    /// file has.
    pub fn open_with(name: impl FileName, append: bool) -> Result<Writer, Throwable> {
        let to = FileOutputStream::open_with(name, append)?;
        Ok(OutputStreamWriter::made(to, "java.io.FileWriter", false))
    }
}
