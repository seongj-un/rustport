//! `java.lang.System`: `System.in`, `System.out`, `System.err`,
//! `System.arraycopy`, the environment and the end of the program.
//!
//! All three streams are UTF-8. In the JDK `System.in` is read as UTF-8 in
//! every locale; `System.out` and `System.err` take the charset of the
//! locale, which is UTF-8 where rustport records a program
//! (`LC_ALL=C.UTF-8`).

use std::any::TypeId;

use super::array::bad_copy;
use super::{Array, Chars, InputStream, JString, PrintStream, Throwable, V, Value, utf8};

thread_local! {
    static IN: InputStream = InputStream::over(std::io::stdin());
    static OUT: PrintStream = PrintStream::over(std::io::stdout());
    static ERR: PrintStream = PrintStream::over(std::io::stderr());
}

/// `System.in`.
pub fn input() -> InputStream {
    IN.with(Clone::clone)
}

/// `System.out` as a value: the stream that [`out_print`] and the others
/// write to.
pub fn out() -> PrintStream {
    OUT.with(Clone::clone)
}

/// `System.err` as a value.
pub fn err() -> PrintStream {
    ERR.with(Clone::clone)
}

/// `System.out.print(x)`, but for a `char[]`.
pub fn out_print<T: Value + ?Sized>(x: &T) {
    out().print(x);
}

/// `System.out.println(x)`, but for a `char[]`; `System.out.println()` is
/// `jvm::system::out_println("")`.
pub fn out_println<T: Value + ?Sized>(x: &T) {
    out().println(x);
}

/// `System.out.print(chars)` for a `char[]`.
pub fn out_print_chars(chars: &impl Chars) {
    out().print_chars(chars);
}

/// `System.out.println(chars)` for a `char[]`.
pub fn out_println_chars(chars: &impl Chars) {
    out().println_chars(chars);
}

/// `System.out.printf(format, args)`, which `jvm::printf!` calls.
pub fn out_printf(format: impl Into<JString>, args: &[V]) -> Result<(), Throwable> {
    out().printf(format, args)
}

/// `System.out.flush()`: only `write(int)` leaves something for it.
pub fn out_flush() {
    out().flush();
}

/// `System.err.print(x)`, but for a `char[]`.
pub fn err_print<T: Value + ?Sized>(x: &T) {
    err().print(x);
}

/// `System.err.println(x)`, but for a `char[]`.
pub fn err_println<T: Value + ?Sized>(x: &T) {
    err().println(x);
}

/// `System.err.print(chars)` for a `char[]`.
pub fn err_print_chars(chars: &impl Chars) {
    err().print_chars(chars);
}

/// `System.err.println(chars)` for a `char[]`.
pub fn err_println_chars(chars: &impl Chars) {
    err().println_chars(chars);
}

/// `System.err.printf(format, args)`, which `jvm::eprintf!` calls.
pub fn err_printf(format: impl Into<JString>, args: &[V]) -> Result<(), Throwable> {
    err().printf(format, args)
}

/// `System.err.flush()`.
pub fn err_flush() {
    err().flush();
}

/// `System.lineSeparator()`: `"\n"`.
pub fn line_separator() -> JString {
    "\n".into()
}

/// `System.getenv(name)`: `None` when the environment has no such variable.
pub fn getenv(name: impl Into<JString>) -> Option<JString> {
    let name = name.into().to_string();
    if name.contains('=') {
        // There is none, but some systems look for what is before it.
        return None;
    }
    let value = std::env::var_os(name)?;
    let units = utf8::decode_all(value.as_encoded_bytes());
    Some(JString::from_units(&units))
}

/// What the JVM calls an array of `T`.
fn kind<T: 'static>() -> &'static str {
    let id = TypeId::of::<T>();
    let kinds = [
        (TypeId::of::<bool>(), "boolean"),
        (TypeId::of::<i8>(), "byte"),
        (TypeId::of::<i16>(), "short"),
        (TypeId::of::<u16>(), "char"),
        (TypeId::of::<i32>(), "int"),
        (TypeId::of::<i64>(), "long"),
        (TypeId::of::<f32>(), "float"),
        (TypeId::of::<f64>(), "double"),
    ];
    let known = kinds.iter().find(|(other, _)| *other == id);
    known.map_or("object array", |(_, name)| name)
}

/// `System.arraycopy(from, from_index, to, to_index, length)`, also within
/// one array.
pub fn arraycopy<T: Clone + 'static>(
    from: &Array<T>,
    from_index: i32,
    to: &Array<T>,
    to_index: i32,
    length: i32,
) -> Result<(), Throwable> {
    let ends = [
        ("source", from_index, from.length()),
        ("destination", to_index, to.length()),
    ];
    let outside = |what: &str, index: i64, size: i32| {
        let kind = kind::<T>();
        Err(bad_copy(&format!(
            "{what} index {index} out of bounds for {kind}[{size}]"
        )))
    };
    for (what, index, size) in ends {
        if index < 0 {
            return outside(what, index.into(), size);
        }
    }
    if length < 0 {
        return Err(bad_copy(&format!("length {length} is negative")));
    }
    for (what, index, size) in ends {
        let end = i64::from(index) + i64::from(length);
        if end > size.into() {
            return outside(&["last ", what].concat(), end, size);
        }
    }
    let (from_index, to_index, length) = (from_index as usize, to_index as usize, length as usize);
    let part = from.with(|from| from[from_index..from_index + length].to_vec());
    to.with(|to| to[to_index..to_index + length].clone_from_slice(&part));
    Ok(())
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
