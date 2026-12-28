//! Integer parsing and printing in a radix, shared by `integer`, `long`,
//! `short` and `byte`.

use super::{JString, Text, Throwable, character};

pub const MIN_RADIX: i32 = 2;
pub const MAX_RADIX: i32 = 36;

pub fn number_format(message: impl Text) -> Throwable {
    Throwable::new("java.lang.NumberFormatException", message)
}

/// `For input string: "x"`, with the radix when it is not 10.
fn bad_input(text: &JString, radix: i32) -> Throwable {
    let message = JString::new("For input string: \"")
        .concat(text)
        .concat("\"");
    number_format(match radix {
        10 => message,
        _ => message.concat(format!(" under radix {radix}")),
    })
}

/// The string to read, after the checks on it and on the radix.
fn input(text: impl Text, radix: i32) -> Result<JString, Throwable> {
    let Some(text) = text.text() else {
        return Err(number_format("Cannot parse null string"));
    };
    if radix < MIN_RADIX {
        return Err(number_format(format!(
            "radix {radix} less than Character.MIN_RADIX"
        )));
    }
    if radix > MAX_RADIX {
        return Err(number_format(format!(
            "radix {radix} greater than Character.MAX_RADIX"
        )));
    }
    Ok(text)
}

/// Why digits have no value, whichever is met first.
enum Bad {
    /// No digit where one has to be.
    Digit,
    /// The value is past the limit.
    Range,
}

/// The value of `digits`, up to `limit`.
fn magnitude(digits: &[u16], radix: i32, limit: u64) -> Result<u64, Bad> {
    if digits.is_empty() {
        return Err(Bad::Digit);
    }
    let mut value = 0u64;
    for unit in digits {
        let digit = u64::try_from(character::digit(*unit, radix)).map_err(|_| Bad::Digit)?;
        value = value
            .checked_mul(radix as u64)
            .and_then(|v| v.checked_add(digit))
            .filter(|v| *v <= limit)
            .ok_or(Bad::Range)?;
    }
    Ok(value)
}

/// `parseInt` and `parseLong`: `max` is the type's `MAX_VALUE`.
pub fn parse(text: impl Text, radix: i32, max: i64) -> Result<i64, Throwable> {
    let text = input(text, radix)?;
    let units = text.to_char_array();
    let negative = units.first() == Some(&(b'-' as u16));
    let signed = negative || units.first() == Some(&(b'+' as u16));
    let limit = max as u64 + u64::from(negative);
    match magnitude(&units[usize::from(signed)..], radix, limit) {
        Ok(value) if negative => Ok((value as i64).wrapping_neg()),
        Ok(value) => Ok(value as i64),
        Err(_) => Err(bad_input(&text, radix)),
    }
}

/// `parseShort` and `parseByte`: an `int` in the range of the type.
pub fn parse_narrow(text: impl Text, radix: i32, max: i64) -> Result<i64, Throwable> {
    let given = text.text();
    let value = parse(&given, radix, i64::from(i32::MAX))?;
    if value < -max - 1 || value > max {
        return Err(number_format(
            JString::new("Value out of range. Value:\"")
                .concat(given.unwrap_or_else(|| JString::new("null")))
                .concat(format!("\" Radix:{radix}")),
        ));
    }
    Ok(value)
}

/// `parseUnsignedInt` and `parseUnsignedLong`; `name` is `int` or `long`.
pub fn parse_unsigned(text: impl Text, radix: i32, max: u64, name: &str) -> Result<u64, Throwable> {
    let text = input(text, radix)?;
    let units = text.to_char_array();
    if units.first() == Some(&(b'-' as u16)) {
        return Err(number_format(
            JString::new("Illegal leading minus sign on unsigned string ")
                .concat(&text)
                .concat("."),
        ));
    }
    let digits = &units[usize::from(units.first() == Some(&(b'+' as u16)))..];
    magnitude(digits, radix, max).map_err(|bad| match bad {
        Bad::Digit => bad_input(&text, radix),
        Bad::Range => number_format(
            JString::new("String value ")
                .concat(&text)
                .concat(format!(" exceeds range of unsigned {name}.")),
        ),
    })
}

/// `Integer.decode` and `Long.decode`: `0x`, `0X`, `#` and a leading `0`
/// name the radix.
pub fn decode(text: impl Into<JString>, max: i64) -> Result<i64, Throwable> {
    let text = text.into();
    let units = text.to_char_array();
    let at = |i: usize| units.get(i).copied().map_or(0, u32::from);
    if units.is_empty() {
        return Err(number_format("Zero length string"));
    }
    let negative = at(0) == '-' as u32;
    let mut start = usize::from(negative || at(0) == '+' as u32);
    let mut radix = 10;
    if at(start) == '0' as u32 && (at(start + 1) | 0x20) == 'x' as u32 {
        radix = 16;
        start += 2;
    } else if at(start) == '#' as u32 {
        radix = 16;
        start += 1;
    } else if at(start) == '0' as u32 && units.len() > start + 1 {
        radix = 8;
        start += 1;
    }
    if at(start) == '-' as u32 || at(start) == '+' as u32 {
        return Err(number_format("Sign character in wrong position"));
    }
    let digits = JString::from_units(&units[start..]);
    if negative {
        parse(JString::new("-").concat(digits), radix, max)
    } else {
        parse(digits, radix, max)
    }
}

/// `toString(value, radix)`: a radix outside 2 to 36 counts as 10.
pub fn to_string(value: i64, radix: i32) -> String {
    let radix = if (MIN_RADIX..=MAX_RADIX).contains(&radix) {
        radix as u64
    } else {
        10
    };
    let digits = to_unsigned(value.unsigned_abs(), radix);
    if value < 0 {
        format!("-{digits}")
    } else {
        digits
    }
}

fn to_unsigned(mut value: u64, radix: u64) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(char::from(
            b"0123456789abcdefghijklmnopqrstuvwxyz"[(value % radix) as usize],
        ));
        value /= radix;
        if value == 0 {
            return digits.iter().rev().collect();
        }
    }
}
