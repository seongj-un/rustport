//! rustport: convert existing Python, TypeScript and C programs to Rust and
//! check that the converted program behaves exactly like the original.
//!
//! - The judging ground: sample loading ([`sample`]), the case runner
//!   ([`exec`], [`outcome`]), the `record` and `compare` commands
//!   ([`commands`]) and the sandbox ([`sandbox`]).
//! - The converter (`convert`; C up to the skeleton so far): the frontends
//!   ([`frontend`], [`frontend_c`]) write the intermediate representation ([`ir`]), the
//!   rules write the skeleton ([`skeleton`]), the model fills the functions
//!   ([`fill`], [`llm`]) and the verify loop builds and checks the result
//!   ([`verify`]); [`convert`] ties them together.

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
pub mod frontend_c;
pub mod frontend_go;
pub mod frontend_jvm;
pub mod fsutil;
pub mod ir;
pub mod lang;
pub mod llm;
pub mod outcome;
pub mod partial;
pub mod sample;
pub mod sandbox;
pub mod skeleton;
pub mod text;
mod tool_cache;
pub mod verify;

#[cfg(not(target_os = "linux"))]
compile_error!("rustport runs on Linux only (Landlock, seccomp, /proc)");
