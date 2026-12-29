//! `java.nio.file.StandardOpenOption`.

/// How a function of `Files` that writes opens the file. Without any it
/// makes the file, or empties it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardOpenOption {
    Read,
    Write,
    Append,
    TruncateExisting,
    Create,
    CreateNew,
}
