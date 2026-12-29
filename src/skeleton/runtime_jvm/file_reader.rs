//! `java.io.FileReader`.

use super::{FileInputStream, FileName, InputStreamReader, Reader, Throwable};

/// The constructors of `java.io.FileReader`, which give a [`Reader`] of
/// UTF-8. What is not UTF-8 is read as U+FFFD, as in the JDK.
pub struct FileReader;

impl FileReader {
    /// `new FileReader(name)` for a string or a `File`:
    /// `FileNotFoundException` when it cannot be opened.
    pub fn open(name: impl FileName) -> Result<Reader, Throwable> {
        let from = FileInputStream::open(name)?;
        Ok(InputStreamReader::made(from, "java.io.FileReader", false))
    }
}
