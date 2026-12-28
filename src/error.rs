//! The error that ends a command, and the exit code it maps to.

use std::fmt;

use crate::text::escape_controls;

/// Exit code when every case passed.
pub const EXIT_OK: u8 = 0;
/// Exit code for a mismatch or a run that could not finish (build, spawn, I/O).
pub const EXIT_FAILED: u8 = 1;
/// Exit code for wrong arguments, a missing folder or an invalid `sample.toml`/`case.toml`.
pub const EXIT_USAGE: u8 = 2;

/// What kind of failure ended the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Wrong arguments, a missing folder or an invalid sample file (exit code 2).
    Usage,
    /// The command was valid but could not finish (exit code 1).
    Failed,
}

/// An error that ends a command: one Korean line saying what is wrong and why,
/// plus an optional log (the tail of a failed build's output).
#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    message: String,
    log: Option<String>,
}

impl Error {
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Usage, message.into())
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Failed, message.into())
    }

    fn new(kind: ErrorKind, message: String) -> Self {
        // One line, whatever a path or a name from outside puts in it: a
        // value the caller escaped already stays as it is.
        let message = escape_controls(&message.replace(['\n', '\r'], " "));
        Self {
            kind,
            message,
            log: None,
        }
    }

    /// Attaches output that explains the error (shown indented under the message).
    pub fn with_log(mut self, log: impl Into<String>) -> Self {
        let log = log.into();
        if !log.trim().is_empty() {
            self.log = Some(log);
        }
        self
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn log(&self) -> Option<&str> {
        self.log.as_deref()
    }

    pub fn exit_code(&self) -> u8 {
        match self.kind {
            ErrorKind::Usage => EXIT_USAGE,
            ErrorKind::Failed => EXIT_FAILED,
        }
    }

    /// Prints `rustport: <message>` to stderr, then the log lines prefixed with `  | `.
    pub fn print(&self) {
        note!("rustport: {}", self.message);
        if let Some(log) = &self.log {
            for line in log.lines() {
                note!("  | {}", escape_controls(line));
            }
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_follow_the_kind() {
        assert_eq!(Error::usage("x").exit_code(), EXIT_USAGE);
        assert_eq!(Error::failed("x").exit_code(), EXIT_FAILED);
    }

    #[test]
    fn message_stays_on_one_line_and_empty_logs_are_dropped() {
        let err = Error::failed("a\nb\rc").with_log("  \n");
        assert_eq!(err.message(), "a b c");
        assert_eq!(err.log(), None);
        // Issue #206: what a caller did not escape does not reach the
        // screen, and what it did is not escaped twice.
        for (given, shown) in [
            ("run: \u{1b}[2Ja\u{202e}b", "run: \\u{1b}[2Ja\\u{202e}b"),
            ("run: \\u{1b}[2Ja\\nb", "run: \\u{1b}[2Ja\\nb"),
            ("종류 `x` 'y'", "종류 `x` 'y'"),
        ] {
            assert_eq!(Error::usage(given).message(), shown);
            assert_eq!(Error::failed(given).to_string(), shown);
        }
        assert_eq!(
            Error::failed("x").with_log("cargo said").log(),
            Some("cargo said")
        );
    }
}
