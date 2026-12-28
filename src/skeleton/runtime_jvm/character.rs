//! `java.lang.Character`: the static methods. Each takes a `char` (`u16`)
//! or a code point (`i32`), as Java's two overloads do; the classes and the
//! case mappings are the JDK's (`tables.rs`).

use super::tables;
use super::{Array, JString, Throwable};

/// `Character.MIN_RADIX`.
pub const MIN_RADIX: i32 = super::radix::MIN_RADIX;
/// `Character.MAX_RADIX`.
pub const MAX_RADIX: i32 = super::radix::MAX_RADIX;
/// `Character.MIN_VALUE`.
pub const MIN_VALUE: u16 = 0;
/// `Character.MAX_VALUE`.
pub const MAX_VALUE: u16 = u16::MAX;

/// A `char` (`u16`) or a code point (`i32`).
pub trait CharOrInt: Copy + Into<i32> {
    /// The cast from a code point.
    fn from_code(code: i32) -> Self;
}

impl CharOrInt for u16 {
    fn from_code(code: i32) -> u16 {
        code as u16
    }
}

impl CharOrInt for i32 {
    fn from_code(code: i32) -> i32 {
        code
    }
}

/// The last entry that starts at or before `code`.
fn entry<T>(table: &[T], code: i32, first: impl Fn(&T) -> u32) -> Option<&T> {
    let code = u32::try_from(code).ok()?;
    table[..table.partition_point(|e| first(e) <= code)].last()
}

fn is_in(table: &[(u32, u32, u32)], c: impl Into<i32>) -> bool {
    let code = c.into();
    entry(table, code, |e| e.0).is_some_and(|(first, last, step)| {
        code as u32 <= *last && (code as u32 - first).is_multiple_of(*step)
    })
}

fn map(table: &[(u32, u32, u32, i32)], code: i32) -> i32 {
    match entry(table, code, |e| e.0) {
        Some((first, last, step, add))
            if code as u32 <= *last && (code as u32 - first).is_multiple_of(*step) =>
        {
            code + add
        }
        _ => code,
    }
}

/// `Character.isLetter(c)`.
pub fn is_letter(c: impl Into<i32>) -> bool {
    is_in(tables::LETTER, c)
}

/// `Character.isDigit(c)`: the decimal digits of every script.
pub fn is_digit(c: impl Into<i32>) -> bool {
    is_in(tables::DIGIT, c)
}

/// `Character.isLetterOrDigit(c)`.
pub fn is_letter_or_digit(c: impl Into<i32>) -> bool {
    let code = c.into();
    is_letter(code) || is_digit(code)
}

/// `Character.isAlphabetic(c)`.
pub fn is_alphabetic(c: impl Into<i32>) -> bool {
    is_in(tables::ALPHABETIC, c)
}

/// `Character.isUpperCase(c)`.
pub fn is_upper_case(c: impl Into<i32>) -> bool {
    is_in(tables::UPPER, c)
}

/// `Character.isLowerCase(c)`.
pub fn is_lower_case(c: impl Into<i32>) -> bool {
    is_in(tables::LOWER, c)
}

/// `Character.isWhitespace(c)`: not the no-break spaces.
pub fn is_whitespace(c: impl Into<i32>) -> bool {
    is_in(tables::WHITESPACE, c)
}

/// `Character.isSpaceChar(c)`: the no-break spaces too, but no tab or
/// newline.
pub fn is_space_char(c: impl Into<i32>) -> bool {
    is_in(tables::SPACE_CHAR, c)
}

/// `Character.isISOControl(c)`.
pub fn is_iso_control(c: impl Into<i32>) -> bool {
    matches!(c.into(), 0..=0x1F | 0x7F..=0x9F)
}

/// `Character.toUpperCase(c)`: one character for one (`'ß'` stays).
pub fn to_upper_case<C: CharOrInt>(c: C) -> C {
    C::from_code(map(tables::TO_UPPER, c.into()))
}

/// `Character.toLowerCase(c)`.
pub fn to_lower_case<C: CharOrInt>(c: C) -> C {
    C::from_code(map(tables::TO_LOWER, c.into()))
}

/// `Character.getNumericValue(c)`: 0 to 9 for digits, 10 to 35 for Latin
/// letters, -1 for no number, -2 for a fraction.
pub fn get_numeric_value(c: impl Into<i32>) -> i32 {
    let code = c.into();
    match entry(tables::NUMERIC, code, |e| e.0) {
        Some((first, last, value, step)) if code as u32 <= *last => {
            value + step * (code - *first as i32)
        }
        _ => -1,
    }
}

/// `Character.digit(c, radix)`: -1 when `c` is no digit in `radix`.
pub fn digit(c: impl Into<i32>, radix: i32) -> i32 {
    let code = c.into();
    let value = match code {
        // Latin letters, also the full-width ones.
        0x41..=0x5A => code - 0x41 + 10,
        0x61..=0x7A => code - 0x61 + 10,
        0xFF21..=0xFF3A => code - 0xFF21 + 10,
        0xFF41..=0xFF5A => code - 0xFF41 + 10,
        _ => match entry(tables::DIGIT, code, |e| e.0) {
            // Each run of digits is a number of blocks from zero to nine.
            Some((first, last, _)) if code as u32 <= *last => (code - *first as i32) % 10,
            _ => -1,
        },
    };
    if (MIN_RADIX..=MAX_RADIX).contains(&radix) && value < radix {
        value
    } else {
        -1
    }
}

/// `Character.forDigit(digit, radix)`: `'\0'` when it is no digit in
/// `radix`.
pub fn for_digit(digit: i32, radix: i32) -> u16 {
    if (MIN_RADIX..=MAX_RADIX).contains(&radix) && (0..radix).contains(&digit) {
        char::from_digit(digit as u32, 36).map_or(0, |c| c as u16)
    } else {
        0
    }
}

/// `Character.compare(a, b)`: the difference, not -1, 0 or 1.
pub fn compare(a: u16, b: u16) -> i32 {
    i32::from(a) - i32::from(b)
}

/// `Character.toString(c)`, `String.valueOf(c)` of a `char`, and
/// `Character.toString(codePoint)`: `IllegalArgumentException` for an `int`
/// that is no code point.
pub fn to_string(c: impl Into<i32>) -> Result<JString, Throwable> {
    Ok(JString::from_units(&units_of(c.into())?))
}

/// `Character.toChars(codePoint)`: one or two units.
pub fn to_chars(c: impl Into<i32>) -> Result<Array<u16>, Throwable> {
    units_of(c.into()).map(Array::from)
}

pub(super) fn units_of(code: i32) -> Result<Vec<u16>, Throwable> {
    match code {
        0..=0xFFFF => Ok(vec![code as u16]),
        0x1_0000..=0x10_FFFF => {
            let above = code - 0x1_0000;
            Ok(vec![
                0xD800 + (above >> 10) as u16,
                0xDC00 + (above & 0x3FF) as u16,
            ])
        }
        _ => Err(Throwable::new(
            "java.lang.IllegalArgumentException",
            format!("Not a valid Unicode code point: 0x{code:X}"),
        )),
    }
}

/// `Character.charCount(codePoint)`: 2 from U+10000 on, else 1.
pub fn char_count(code: i32) -> i32 {
    if code >= 0x1_0000 { 2 } else { 1 }
}

/// `Character.isValidCodePoint(codePoint)`.
pub fn is_valid_code_point(code: i32) -> bool {
    (0..=0x10_FFFF).contains(&code)
}

/// `Character.isSurrogate(c)`.
pub fn is_surrogate(c: u16) -> bool {
    (0xD800..=0xDFFF).contains(&c)
}

/// `Character.isHighSurrogate(c)`: the first half of a pair.
pub fn is_high_surrogate(c: u16) -> bool {
    (0xD800..=0xDBFF).contains(&c)
}

/// `Character.isLowSurrogate(c)`: the second half of a pair.
pub fn is_low_surrogate(c: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&c)
}

/// `Character.isSurrogatePair(high, low)`.
pub fn is_surrogate_pair(high: u16, low: u16) -> bool {
    is_high_surrogate(high) && is_low_surrogate(low)
}

/// `Character.toCodePoint(high, low)`, for a surrogate pair.
pub fn to_code_point(high: u16, low: u16) -> i32 {
    ((i32::from(high) - 0xD800) << 10) + (i32::from(low) - 0xDC00) + 0x1_0000
}
