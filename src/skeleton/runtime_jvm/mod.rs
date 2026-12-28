//! The JVM runtime every converted Java or Kotlin crate gets as
//! `src/jvm.rs` and its submodules in `src/jvm/`: the parts of the JDK's
//! standard library a converted program needs, with the results and
//! messages of JDK 25 (`JvmExpected.java` in rustport checks them against a
//! real run).
//!
//! Conventions, so converted code reads the same everywhere:
//! - A Java class is a module or a type of the same name, a Java method the
//!   function of the same name in snake_case: `Integer.parseInt(s)` is
//!   `jvm::integer::parse_int(&s)?`, `s.charAt(i)` is `s.char_at(i)?`.
//! - What can throw gives `Result<T, jvm::Throwable>`.
//! - `int` is `i32`, `long` `i64`, `short` `i16`, `byte` `i8`, `char` `u16`
//!   (a UTF-16 unit), `String` [`JString`]. A value that can be `null` is
//!   an `Option`.
//! - `+`, `-` and `*` on `int` and `long` wrap: `a.wrapping_add(b)`. `/`,
//!   `%` and the shifts are [`div`], [`rem`], [`shl`], [`shr`] and
//!   [`ushr`]. `/` and `%` on `double` and `float` are Rust's own.
//! - A cast between integer types is Rust's `as` (`(byte) i` is `i as i8`,
//!   `(int) c` is `c as i32`), and so is one from an integer to `double` or
//!   `float`. From `double` or `float` it is [`to_int`] and the others.
//! - Where the JDK's answer is not known here, the program stops with a
//!   message (a panic, which no `catch` sees) instead of going on with
//!   another one.

#![allow(dead_code, unused_macros)]
// Converted crates are edition 2021, which has no `if let` chains.
#![allow(clippy::collapsible_if)]

pub mod byte;
pub mod character;
pub mod collections;
mod decimal;
pub mod double;
pub mod float;
pub mod format;
pub mod hash;
pub mod integer;
pub mod long;
pub mod math;
mod radix;
mod random;
mod raw_hash_map;
mod raw_linked_hash_map;
pub mod short;
pub mod strict_math;
mod string;
mod string_builder;
pub mod system;
mod tables;
mod throwable;
mod value;

#[allow(unused_imports)]
pub use hash::Key;
#[allow(unused_imports)]
pub use math::{Int, Num};
#[allow(unused_imports)]
pub use random::Random;
#[allow(unused_imports)]
pub use raw_hash_map::{Cursor, Entry, RawHashMap, Walk};
#[allow(unused_imports)]
pub use raw_linked_hash_map::RawLinkedHashMap;
#[allow(unused_imports)]
#[cfg(test)]
pub use string::COPIES;
#[allow(unused_imports)]
pub use string::{JString, Needle, Text};
#[allow(unused_imports)]
pub use string_builder::StringBuilder;
pub use throwable::Throwable;
pub use value::{V, Value};

/// Stops the program where the JDK goes on with an answer this runtime does
/// not know. A panic, not an exception: the program must not catch it and
/// go on with something else.
pub(crate) fn unsupported(what: &str) -> ! {
    panic!("{what} is outside rustport's JVM runtime");
}

/// A value for [`format::format`] and the others: `jvm::v(&x)`.
pub fn v<T: Value + ?Sized>(x: &T) -> V {
    x.value()
}

/// `String.valueOf(x)`, `"" + x`: the text of any value, `null` for `None`.
pub fn string_of<T: Value + ?Sized>(x: &T) -> JString {
    x.value().text()
}

/// `a / b` on `int` or `long`: toward zero, `MIN_VALUE / -1` is
/// `MIN_VALUE`, and `ArithmeticException: / by zero`.
pub fn div<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    if b == T::ZERO {
        return Err(math::by_zero());
    }
    Ok(a.wrapping_div(b))
}

/// `a % b` on `int` or `long`: the sign of `a`, and `ArithmeticException:
/// / by zero`.
pub fn rem<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    if b == T::ZERO {
        return Err(math::by_zero());
    }
    Ok(a.wrapping_rem(b))
}

/// `a << n`: only the low 5 bits of `n` count for an `int`, 6 for a `long`.
pub fn shl<T: Int>(a: T, n: impl Int) -> T {
    a.shift_left(n.low_bits())
}

/// `a >> n`, keeping the sign; `n` as for [`shl`].
pub fn shr<T: Int>(a: T, n: impl Int) -> T {
    a.shift_right(n.low_bits())
}

/// `a >>> n`, filling with zeros; `n` as for [`shl`].
pub fn ushr<T: Int>(a: T, n: impl Int) -> T {
    a.shift_right_zeros(n.low_bits())
}

/// `(int) x` for a `double` or a `float`: toward zero, the nearest end of
/// the range when `x` is outside it, 0 for `NaN`.
pub fn to_int(x: impl Into<f64>) -> i32 {
    x.into() as i32
}

/// `(long) x` for a `double` or a `float`, as [`to_int`].
pub fn to_long(x: impl Into<f64>) -> i64 {
    x.into() as i64
}

/// `(short) x` for a `double` or a `float`: `(short) (int) x`, so the low
/// 16 bits of the `int` (`(short) 70000.0` is 4464).
pub fn to_short(x: impl Into<f64>) -> i16 {
    to_int(x) as i16
}

/// `(byte) x` for a `double` or a `float`: `(byte) (int) x`.
pub fn to_byte(x: impl Into<f64>) -> i8 {
    to_int(x) as i8
}

/// `(char) x` for a `double` or a `float`: `(char) (int) x`.
pub fn to_char(x: impl Into<f64>) -> u16 {
    to_int(x) as u16
}

// The macros name `jvm::` at the place they are used: every converted
// module has `use crate::jvm;`.

/// `String.format(format, args...)`: `jvm::format!("%d %s", n, name)?`.
macro_rules! format_values {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        jvm::format::format($format, &[$(jvm::v(&$arg)),*])
    };
}

/// `System.out.printf(format, args...)`: `jvm::printf!("%d%n", n)?`.
macro_rules! print_format {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        jvm::system::out_printf($format, &[$(jvm::v(&$arg)),*])
    };
}

/// `System.err.printf(format, args...)`: `jvm::eprintf!("%d%n", n)?`.
macro_rules! error_print_format {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        jvm::system::err_printf($format, &[$(jvm::v(&$arg)),*])
    };
}

/// `a + b + ...` where one of the first two is a string: `jvm::concat!(a, 1,
/// "x")`. Numbers before the first string are added first in Java.
macro_rules! concat_values {
    ($($arg:expr),+ $(,)?) => {{
        let mut text = jvm::StringBuilder::new();
        $(text.append(&$arg);)+
        text.to_jstring()
    }};
}

#[allow(unused_imports)]
pub(crate) use {
    concat_values as concat, error_print_format as eprintf, format_values as format,
    print_format as printf,
};
