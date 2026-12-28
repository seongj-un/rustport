//! `java.lang.System`: `System.out`, `System.err` and the end of the
//! program.
//!
//! The text goes out as UTF-8, an unpaired surrogate as `?`, and at once: a
//! question without a newline is there before the program waits for the
//! answer. A closed stdout is ignored, as Java's `PrintStream` does.

use std::io::Write;

use super::format::format_to;
use super::{JString, Throwable, V, Value};

fn write(out: &mut dyn Write, text: &JString) {
    let _ = out
        .write_all(text.to_string().as_bytes())
        .and_then(|()| out.flush());
}

/// `System.out.print(x)`, with `String.valueOf(chars)` for a `char[]`.
pub fn out_print<T: Value + ?Sized>(x: &T) {
    write(&mut std::io::stdout().lock(), &super::string_of(x));
}

/// `System.out.println(x)`; `System.out.println()` is
/// `jvm::system::out_println("")`.
pub fn out_println<T: Value + ?Sized>(x: &T) {
    let line = super::string_of(x).concat("\n");
    write(&mut std::io::stdout().lock(), &line);
}

/// `System.err.print(x)`.
pub fn err_print<T: Value + ?Sized>(x: &T) {
    write(&mut std::io::stderr().lock(), &super::string_of(x));
}

/// `System.err.println(x)`.
pub fn err_println<T: Value + ?Sized>(x: &T) {
    let line = super::string_of(x).concat("\n");
    write(&mut std::io::stderr().lock(), &line);
}

/// `System.out.printf(format, args)`, which `jvm::printf!` calls.
pub fn out_printf(format: impl Into<JString>, args: &[V]) -> Result<(), Throwable> {
    write_format(&mut std::io::stdout().lock(), format, args)
}

/// `System.err.printf(format, args)`, which `jvm::eprintf!` calls.
pub fn err_printf(format: impl Into<JString>, args: &[V]) -> Result<(), Throwable> {
    write_format(&mut std::io::stderr().lock(), format, args)
}

/// Writes `String.format(format, args)` piece by piece: what comes before a
/// conversion that throws is out already.
pub fn write_format(
    out: &mut dyn Write,
    format: impl Into<JString>,
    args: &[V],
) -> Result<(), Throwable> {
    format_to(&mut |piece| write(out, piece), format, args)
}

/// `System.exit(status)`.
pub fn exit(status: i32) -> ! {
    std::process::exit(status)
}

/// What Java writes to stderr when `main` throws `e`, without the lines of
/// the stack.
pub fn uncaught_text(e: &Throwable) -> String {
    format!("Exception in thread \"main\" {}", e.stack_trace_text())
}

/// The end of a program whose `main` threw `e`: its text on stderr and the
/// exit status 1.
pub fn uncaught(e: &Throwable) -> ! {
    err_print(uncaught_text(e).as_str());
    exit(1)
}
