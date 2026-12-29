//! `java.io.FileInputStream`.

use super::{FileName, InputStream, Throwable, disk};

/// The constructors of `java.io.FileInputStream`, which give an
/// [`InputStream`].
pub struct FileInputStream;

impl FileInputStream {
    /// `new FileInputStream(name)` for a string or a `File`:
    /// `FileNotFoundException` when it cannot be opened.
    pub fn open(name: impl FileName) -> Result<InputStream, Throwable> {
        let name = name.file().get_path();
        let file = disk::open_to_read(&name)?;
        Ok(InputStream::of_file(file, name))
    }
}
