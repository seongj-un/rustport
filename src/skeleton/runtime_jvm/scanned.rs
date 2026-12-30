//! The numbers of a `Scanner`: the grammar in the documentation of
//! `java.util.Scanner`, for a locale whose separators are `,` and `.`.

use super::{JString, character, double, integer, long};

/// Reads a token. An error is the message of the
/// `InputMismatchException`, which has none for what is no number at all.
pub(super) type Read<T> = fn(&[u16]) -> Result<T, Option<JString>>;

const COMMA: i32 = ',' as i32;
const POINT: i32 = '.' as i32;

fn is_ascii_digit(c: i32) -> bool {
    (0x30..=0x39).contains(&c)
}

fn is_digit(c: &i32) -> bool {
    is_ascii_digit(*c) || (*c >= 0x80 && character::is_digit(*c))
}

fn all_digits(text: &[i32]) -> bool {
    text.iter().all(is_digit)
}

/// `Numeral`: digits, or groups of three after one that does not start with 0.
fn is_numeral(text: &[i32]) -> bool {
    if all_digits(text) {
        return !text.is_empty();
    }
    let mut groups = text.split(|c| *c == COMMA);
    let first = groups.next().unwrap_or_default();
    (1..=3).contains(&first.len())
        && first[0] != '0' as i32
        && all_digits(first)
        && groups.all(|g| g.len() == 3 && all_digits(g))
}

fn without_sign(text: &[i32]) -> &[i32] {
    match text {
        [sign, rest @ ..] if [0x2B, 0x2D].contains(sign) => rest,
        _ => text,
    }
}

/// `Decimal` without its sign.
fn is_decimal(text: &[i32]) -> bool {
    let is_e = |c: &i32| [0x65, 0x45].contains(c);
    let (number, exponent) = match text.iter().position(is_e) {
        Some(e) => (&text[..e], Some(without_sign(&text[e + 1..]))),
        None => (text, None),
    };
    if exponent.is_some_and(|e| e.is_empty() || !all_digits(e)) {
        return false;
    }
    match number.iter().position(|c| *c == POINT) {
        None => is_numeral(number),
        Some(p) => {
            let (whole, part) = (&number[..p], &number[p + 1..]);
            all_digits(part) && (is_numeral(whole) || (whole.is_empty() && !part.is_empty()))
        }
    }
}

/// `HexFloat` without its sign.
fn is_hex_float(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) else {
        return false;
    };
    let (number, exponent) = match rest.split_once(['p', 'P']) {
        Some((number, exponent)) => (number, Some(exponent)),
        None => (rest, None),
    };
    let hex = |text: &str| text.bytes().all(|b| b.is_ascii_hexdigit());
    let digits = |e: &str| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && e.bytes().all(|b| b.is_ascii_digit())
    };
    number
        .split_once('.')
        .is_some_and(|(a, b)| hex(a) && hex(b) && !b.is_empty())
        && exponent.is_none_or(digits)
}

fn without_commas(token: &[u16]) -> JString {
    let units: Vec<u16> = token.iter().copied().filter(|c| *c != 0x2C).collect();
    JString::from_units(&units)
}

fn whole(token: &[u16]) -> Result<JString, Option<JString>> {
    let text: Vec<i32> = JString::from_units(token).points().collect();
    match is_numeral(without_sign(&text)) {
        true => Ok(without_commas(token)),
        false => Err(None),
    }
}

pub(super) fn int(token: &[u16]) -> Result<i32, Option<JString>> {
    integer::parse_int(whole(token)?).map_err(|e| e.get_message())
}

pub(super) fn long(token: &[u16]) -> Result<i64, Option<JString>> {
    long::parse_long(whole(token)?).map_err(|e| e.get_message())
}

pub(super) fn double(token: &[u16]) -> Result<f64, Option<JString>> {
    let given = JString::from_units(token);
    let text: Vec<i32> = given.points().collect();
    let unsigned = without_sign(&text);
    let number = if is_decimal(unsigned) {
        // `Double.parseDouble` knows the digits of ASCII only. The JDK goes by
        // `char` here, so a digit of two stays, and is no number after all.
        let ascii = |c: &i32| match character::digit(*c, 10) {
            digit @ 0..=9 if *c < 0x1_0000 => 0x30 + digit,
            _ => *c,
        };
        let kept = text.iter().filter(|c| **c != COMMA).map(ascii);
        kept.filter_map(|c| char::from_u32(c as u32)).collect()
    } else {
        let name: String = unsigned
            .iter()
            .filter_map(|c| char::from_u32(*c as u32))
            .collect();
        if !["NaN", "Infinity", "\u{221E}"].contains(&name.as_str()) && !is_hex_float(&name) {
            return Err(None);
        }
        given.to_string()
    };
    double::parse_double(number).map_err(|e| e.get_message())
}

pub(super) fn boolean(token: &[u16]) -> Result<bool, Option<JString>> {
    let token = JString::from_units(token).to_string();
    match token.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(None),
    }
}
