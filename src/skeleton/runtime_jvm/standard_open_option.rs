//! `java.nio.file.StandardOpenOption`.

use super::Enum;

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

impl Enum for StandardOpenOption {
    const CLASS: &'static str = "java.nio.file.StandardOpenOption";

    /// The JDK has more than the six here.
    fn values() -> Vec<StandardOpenOption> {
        super::unsupported("all the constants of java.nio.file.StandardOpenOption")
    }

    fn ordinal(&self) -> i32 {
        *self as i32
    }

    fn name(&self) -> &'static str {
        match self {
            StandardOpenOption::Read => "READ",
            StandardOpenOption::Write => "WRITE",
            StandardOpenOption::Append => "APPEND",
            StandardOpenOption::TruncateExisting => "TRUNCATE_EXISTING",
            StandardOpenOption::Create => "CREATE",
            StandardOpenOption::CreateNew => "CREATE_NEW",
        }
    }
}
