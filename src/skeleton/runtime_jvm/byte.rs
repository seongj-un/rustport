//! `java.lang.Byte`: the static methods; `Byte.valueOf(x)` is the value.

use super::{JString, Text, Throwable, radix};

/// `Byte.MAX_VALUE`.
pub const MAX_VALUE: i8 = i8::MAX;
/// `Byte.MIN_VALUE`.
pub const MIN_VALUE: i8 = i8::MIN;

/// `Byte.parseByte(s)`, `Byte.valueOf(s)`: `NumberFormatException` for
/// anything but a sign and decimal digits, for a value outside the range
/// and for `null`.
pub fn parse_byte(s: impl Text) -> Result<i8, Throwable> {
    parse_byte_radix(s, 10)
}

/// `Byte.parseByte(s, radix)`.
pub fn parse_byte_radix(s: impl Text, radix: i32) -> Result<i8, Throwable> {
    radix::parse_narrow(s, radix, i64::from(i8::MAX)).map(|i| i as i8)
}

/// `Byte.toString(i)`, `String.valueOf(i)`.
pub fn to_string(i: i8) -> JString {
    i.to_string().into()
}

/// `Byte.compare(a, b)`: the difference, not -1, 0 or 1.
pub fn compare(a: i8, b: i8) -> i32 {
    i32::from(a) - i32::from(b)
}

/// `Byte.toUnsignedInt(i)`.
pub fn to_unsigned_int(i: i8) -> i32 {
    i32::from(i as u8)
}
