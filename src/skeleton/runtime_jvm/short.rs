//! `java.lang.Short`: the static methods; `Short.valueOf(x)` is the value.

use super::{JString, Text, Throwable, radix};

/// `Short.MAX_VALUE`.
pub const MAX_VALUE: i16 = i16::MAX;
/// `Short.MIN_VALUE`.
pub const MIN_VALUE: i16 = i16::MIN;

/// `Short.parseShort(s)`, `Short.valueOf(s)`: `NumberFormatException` for
/// anything but a sign and decimal digits, for a value outside the range
/// and for `null`.
pub fn parse_short(s: impl Text) -> Result<i16, Throwable> {
    parse_short_radix(s, 10)
}

/// `Short.parseShort(s, radix)`.
pub fn parse_short_radix(s: impl Text, radix: i32) -> Result<i16, Throwable> {
    radix::parse_narrow(s, radix, i64::from(i16::MAX)).map(|i| i as i16)
}

/// `Short.toString(i)`, `String.valueOf(i)`.
pub fn to_string(i: i16) -> JString {
    i.to_string().into()
}

/// `Short.compare(a, b)`: the difference, not -1, 0 or 1.
pub fn compare(a: i16, b: i16) -> i32 {
    i32::from(a) - i32::from(b)
}

/// `Short.toUnsignedInt(i)`.
pub fn to_unsigned_int(i: i16) -> i32 {
    i32::from(i as u16)
}
