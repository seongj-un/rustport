//! `java.lang.Integer`: the static methods; `Integer.valueOf(x)` is the value.

use super::{Int, JString, Text, Throwable, radix};

/// `Integer.MAX_VALUE`.
pub const MAX_VALUE: i32 = i32::MAX;
/// `Integer.MIN_VALUE`.
pub const MIN_VALUE: i32 = i32::MIN;

/// `Integer.parseInt(s)`, `Integer.valueOf(s)`: `NumberFormatException` for
/// anything but a sign and decimal digits, and for `null`.
pub fn parse_int(s: impl Text) -> Result<i32, Throwable> {
    parse_int_radix(s, 10)
}

/// `Integer.parseInt(s, radix)`.
pub fn parse_int_radix(s: impl Text, radix: i32) -> Result<i32, Throwable> {
    radix::parse(s, radix, i64::from(i32::MAX)).map(|i| i as i32)
}

/// `Integer.parseUnsignedInt(s)`.
pub fn parse_unsigned_int(s: impl Text) -> Result<i32, Throwable> {
    parse_unsigned_int_radix(s, 10)
}

/// `Integer.parseUnsignedInt(s, radix)`.
pub fn parse_unsigned_int_radix(s: impl Text, radix: i32) -> Result<i32, Throwable> {
    radix::parse_unsigned(s, radix, u64::from(u32::MAX), "int").map(|i| i as i32)
}

/// `Integer.decode(s)`: also `0x1f`, `#1f` and `017`.
pub fn decode(s: impl Into<JString>) -> Result<i32, Throwable> {
    radix::decode(s, i64::from(i32::MAX)).map(|i| i as i32)
}

/// `Integer.toString(i)`, `String.valueOf(i)`.
pub fn to_string(i: i32) -> JString {
    i.to_string().into()
}

/// `Integer.toString(i, radix)`: a radix outside 2 to 36 counts as 10.
pub fn to_string_radix(i: i32, radix: i32) -> JString {
    radix::to_string(i64::from(i), radix).into()
}

/// `Integer.toBinaryString(i)`: two's complement, no leading zeros.
pub fn to_binary_string(i: i32) -> JString {
    format!("{i:b}").into()
}

/// `Integer.toOctalString(i)`.
pub fn to_octal_string(i: i32) -> JString {
    format!("{i:o}").into()
}

/// `Integer.toHexString(i)`.
pub fn to_hex_string(i: i32) -> JString {
    format!("{i:x}").into()
}

/// `Integer.toUnsignedString(i)`.
pub fn to_unsigned_string(i: i32) -> JString {
    (i as u32).to_string().into()
}

/// `Integer.toUnsignedLong(i)`.
pub fn to_unsigned_long(i: i32) -> i64 {
    i64::from(i as u32)
}

/// `Integer.compare(a, b)`: -1, 0 or 1.
pub fn compare(a: i32, b: i32) -> i32 {
    a.cmp(&b) as i32
}

/// `Integer.compareUnsigned(a, b)`: -1, 0 or 1.
pub fn compare_unsigned(a: i32, b: i32) -> i32 {
    (a as u32).cmp(&(b as u32)) as i32
}

/// `Integer.divideUnsigned(a, b)`.
pub fn divide_unsigned(a: i32, b: i32) -> Result<i32, Throwable> {
    match (a as u32).checked_div(b as u32) {
        Some(q) => Ok(q as i32),
        None => Err(super::math::by_zero()),
    }
}

/// `Integer.remainderUnsigned(a, b)`.
pub fn remainder_unsigned(a: i32, b: i32) -> Result<i32, Throwable> {
    match (a as u32).checked_rem(b as u32) {
        Some(r) => Ok(r as i32),
        None => Err(super::math::by_zero()),
    }
}

/// `Integer.signum(i)`: -1, 0 or 1.
pub fn signum(i: i32) -> i32 {
    i.signum()
}

/// `Integer.bitCount(i)`.
pub fn bit_count(i: i32) -> i32 {
    i.count_ones() as i32
}

/// `Integer.reverse(i)`: the bits in the other order.
pub fn reverse(i: i32) -> i32 {
    i.reverse_bits()
}

/// `Integer.reverseBytes(i)`.
pub fn reverse_bytes(i: i32) -> i32 {
    i.swap_bytes()
}

/// `Integer.highestOneBit(i)`: 0 for 0.
pub fn highest_one_bit(i: i32) -> i32 {
    if i == 0 {
        0
    } else {
        i32::MIN.shift_right_zeros(i.leading_zeros())
    }
}

/// `Integer.lowestOneBit(i)`: 0 for 0.
pub fn lowest_one_bit(i: i32) -> i32 {
    if i == 0 { 0 } else { 1 << i.trailing_zeros() }
}

/// `Integer.numberOfLeadingZeros(i)`: 32 for 0.
pub fn number_of_leading_zeros(i: i32) -> i32 {
    i.leading_zeros() as i32
}

/// `Integer.numberOfTrailingZeros(i)`: 32 for 0.
pub fn number_of_trailing_zeros(i: i32) -> i32 {
    i.trailing_zeros() as i32
}

/// `Integer.rotateLeft(i, distance)`.
pub fn rotate_left(i: i32, distance: i32) -> i32 {
    i.rotate_left(distance as u32 % 32)
}

/// `Integer.rotateRight(i, distance)`.
pub fn rotate_right(i: i32, distance: i32) -> i32 {
    i.rotate_right(distance as u32 % 32)
}
