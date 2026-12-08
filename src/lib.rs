//! rustport: convert existing Python, TypeScript and C programs to Rust and
//! check that the converted program behaves exactly like the original.
//!
//! Stage 0 ships the judging ground every later stage uses: sample loading
//! ([`sample`]), the case runner ([`exec`], [`outcome`]), the `record` and
//! `compare` commands ([`commands`]) and the LLM backend interface ([`llm`]).
//! There is no converter yet; `convert` only checks its arguments.

/// Prints one line to stdout; a closed stdout is ignored.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

/// Prints one line to stderr; a closed stderr is ignored.
macro_rules! note {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

pub mod cli;
pub mod commands;
pub mod convert;
pub mod crate_check;
pub mod error;
pub mod exec;
pub mod fill;
pub mod frontend;
pub mod fsutil;
pub mod ir;
pub mod lang;
pub mod llm;
pub mod outcome;
pub mod sample;
pub mod sandbox;
pub mod skeleton;
pub mod text;
pub mod verify;

#[cfg(not(target_os = "linux"))]
compile_error!("rustport runs on Linux only (Landlock, seccomp, /proc)");
