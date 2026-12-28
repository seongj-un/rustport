//! `java.lang.Long`: the static methods; `Long.valueOf(x)` is the value.

use super::{Int, JString, Text, Throwable, radix};

/// `Long.MAX_VALUE`.
pub const MAX_VALUE: i64 = i64::MAX;
/// `Long.MIN_VALUE`.
pub const MIN_VALUE: i64 = i64::MIN;

/// `Long.parseLong(s)`, `Long.valueOf(s)`: `NumberFormatException` for
/// anything but a sign and decimal digits, and for `null`.
pub fn parse_long(s: impl Text) -> Result<i64, Throwable> {
    parse_long_radix(s, 10)
}

/// `Long.parseLong(s, radix)`.
pub fn parse_long_radix(s: impl Text, radix: i32) -> Result<i64, Throwable> {
    radix::parse(s, radix, i64::MAX)
}

/// `Long.parseUnsignedLong(s)`.
pub fn parse_unsigned_long(s: impl Text) -> Result<i64, Throwable> {
    parse_unsigned_long_radix(s, 10)
}

/// `Long.parseUnsignedLong(s, radix)`.
pub fn parse_unsigned_long_radix(s: impl Text, radix: i32) -> Result<i64, Throwable> {
    radix::parse_unsigned(s, radix, u64::MAX, "long").map(|i| i as i64)
}

/// `Long.decode(s)`: also `0x1f`, `#1f` and `017`.
pub fn decode(s: impl Into<JString>) -> Result<i64, Throwable> {
    radix::decode(s, i64::MAX)
}

/// `Long.toString(i)`, `String.valueOf(i)`.
pub fn to_string(i: i64) -> JString {
    i.to_string().into()
}

/// `Long.toString(i, radix)`: a radix outside 2 to 36 counts as 10.
pub fn to_string_radix(i: i64, radix: i32) -> JString {
    radix::to_string(i, radix).into()
}

/// `Long.toBinaryString(i)`: two's complement, no leading zeros.
pub fn to_binary_string(i: i64) -> JString {
    format!("{i:b}").into()
}

/// `Long.toOctalString(i)`.
pub fn to_octal_string(i: i64) -> JString {
    format!("{i:o}").into()
}

/// `Long.toHexString(i)`.
pub fn to_hex_string(i: i64) -> JString {
    format!("{i:x}").into()
}

/// `Long.toUnsignedString(i)`.
pub fn to_unsigned_string(i: i64) -> JString {
    (i as u64).to_string().into()
}

/// `Long.compare(a, b)`: -1, 0 or 1.
pub fn compare(a: i64, b: i64) -> i32 {
    a.cmp(&b) as i32
}

/// `Long.compareUnsigned(a, b)`: -1, 0 or 1.
pub fn compare_unsigned(a: i64, b: i64) -> i32 {
    (a as u64).cmp(&(b as u64)) as i32
}

/// `Long.divideUnsigned(a, b)`.
pub fn divide_unsigned(a: i64, b: i64) -> Result<i64, Throwable> {
    match (a as u64).checked_div(b as u64) {
        Some(q) => Ok(q as i64),
        None => Err(super::math::by_zero()),
    }
}

/// `Long.remainderUnsigned(a, b)`.
pub fn remainder_unsigned(a: i64, b: i64) -> Result<i64, Throwable> {
    match (a as u64).checked_rem(b as u64) {
        Some(r) => Ok(r as i64),
        None => Err(super::math::by_zero()),
    }
}

/// `Long.signum(i)`: -1, 0 or 1.
pub fn signum(i: i64) -> i32 {
    i.signum() as i32
}

/// `Long.bitCount(i)`.
pub fn bit_count(i: i64) -> i32 {
    i.count_ones() as i32
}

/// `Long.reverse(i)`: the bits in the other order.
pub fn reverse(i: i64) -> i64 {
    i.reverse_bits()
}

/// `Long.reverseBytes(i)`.
pub fn reverse_bytes(i: i64) -> i64 {
    i.swap_bytes()
}

/// `Long.highestOneBit(i)`: 0 for 0.
pub fn highest_one_bit(i: i64) -> i64 {
    if i == 0 {
        0
    } else {
        i64::MIN.shift_right_zeros(i.leading_zeros())
    }
}

/// `Long.lowestOneBit(i)`: 0 for 0.
pub fn lowest_one_bit(i: i64) -> i64 {
    if i == 0 { 0 } else { 1 << i.trailing_zeros() }
}

/// `Long.numberOfLeadingZeros(i)`: 64 for 0.
pub fn number_of_leading_zeros(i: i64) -> i32 {
    i.leading_zeros() as i32
}

/// `Long.numberOfTrailingZeros(i)`: 64 for 0.
pub fn number_of_trailing_zeros(i: i64) -> i32 {
    i.trailing_zeros() as i32
}

/// `Long.rotateLeft(i, distance)`.
pub fn rotate_left(i: i64, distance: i32) -> i64 {
    i.rotate_left(distance as u32 % 64)
}

/// `Long.rotateRight(i, distance)`.
pub fn rotate_right(i: i64, distance: i32) -> i64 {
    i.rotate_right(distance as u32 % 64)
}
