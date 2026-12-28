//! The decimal digits of `double` and `float`, for `Double.toString`,
//! `Float.toString` and `String.format`, and number text read back.

use super::radix::number_format;
use super::{JString, Throwable};

/// A positive number as its decimal digits `d.ddd` times ten to
/// `exponent`: no zeros at either end.
#[derive(Debug, Clone, PartialEq)]
pub struct Decimal {
    pub digits: String,
    pub exponent: i32,
}

/// Reads Rust's `d.ddde-5`.
fn read(scientific: &str) -> Decimal {
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((scientific, "0"));
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    Decimal {
        digits: digits.trim_end_matches('0').to_string(),
        exponent: exponent.parse().unwrap_or(0),
    }
}

/// The digits `Double.toString` writes for a positive finite `x`: the
/// fewest that read back as `x`, of those the nearest to `x`, and with two
/// equally near the one that ends in an even digit. When one digit is
/// enough, the nearest of two digits is taken instead (`4.9E-324`, though
/// `5E-324` reads back too).
pub fn shortest(x: f64) -> Decimal {
    pick(x, format!("{x:e}"), |text| text.parse() == Ok(x))
}

/// The same for `Float.toString`.
pub fn shortest_float(x: f32) -> Decimal {
    pick(x.into(), format!("{x:e}"), |text| text.parse() == Ok(x))
}

fn pick(x: f64, fewest: String, reads_back: impl Fn(&str) -> bool) -> Decimal {
    let near = read(&fewest);
    if near.digits.len() == 1 {
        let two = format!("{x:.1e}");
        return if reads_back(&two) { read(&two) } else { near };
    }
    // Rust takes the larger of two that are equally near. A number with p
    // binary places has exactly p decimals, the last one a 5, so it lies
    // halfway when p is one more than the decimals of `near`.
    let places = near.digits.len() as i32 - near.exponent;
    if (1..64).contains(&places) && (x * (1_u64 << places) as f64) % 2.0 == 1.0 {
        let exact = read(&format!("{x:.*e}", near.digits.len()));
        let even = Decimal {
            digits: exact.digits[..near.digits.len()].to_string(),
            ..exact
        };
        // Below a power of two the smaller one can read back as another
        // number (2^-24).
        let text = format!(
            "{}e{}",
            even.digits,
            even.exponent + 1 - even.digits.len() as i32
        );
        if even.digits.ends_with(['0', '2', '4', '6', '8']) && reads_back(&text) {
            return Decimal {
                digits: even.digits.trim_end_matches('0').to_string(),
                ..even
            };
        }
    }
    near
}

/// `Double.toString` of a number whose digits are known: `d.ddd` from
/// 10^-3 up to 10^7, else `d.dddE-5`.
pub fn java_text(negative: bool, value: &Decimal) -> String {
    let sign = if negative { "-" } else { "" };
    let Decimal { digits, exponent } = value;
    let point = exponent + 1;
    if (-3..7).contains(exponent) {
        if point <= 0 {
            return format!("{sign}0.{}{digits}", "0".repeat(-point as usize));
        }
        let point = point as usize;
        if digits.len() <= point {
            return format!("{sign}{digits:0<point$}.0");
        }
        return format!("{sign}{}.{}", &digits[..point], &digits[point..]);
    }
    let rest = if digits.len() > 1 { &digits[1..] } else { "0" };
    format!("{sign}{}.{rest}E{exponent}", &digits[..1])
}

/// Number text of `Double.parseDouble` without the spaces around it.
pub enum Number {
    /// Decimal text Rust reads the same way.
    Decimal(String),
    NaN(bool),
    Infinity(bool),
    Hex(Hex),
}

/// `0x1.8p3`: the first bits of the mantissa, whether a one was left out
/// after them, and the power of two they stand for.
pub struct Hex {
    pub negative: bool,
    bits: u64,
    more: bool,
    power: i64,
}

/// Reads `[+-](NaN|Infinity|decimal|hex)`, a decimal or hex number with an
/// `f`, `F`, `d` or `D` after it if it likes; `None` for anything else.
pub fn parse(text: &str) -> Option<Number> {
    let negative = text.starts_with('-');
    let body = text.strip_prefix(['+', '-']).unwrap_or(text);
    match body {
        "NaN" => return Some(Number::NaN(negative)),
        "Infinity" => return Some(Number::Infinity(negative)),
        _ => {}
    }
    let number = body.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(body);
    if let Some(hex) = body.strip_prefix("0x").or(body.strip_prefix("0X")) {
        // `f` and `d` are digits before the `p`, which every one has.
        let hex = hex.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(hex);
        return parse_hex(negative, hex).map(Number::Hex);
    }
    let (mantissa, exponent) = match number.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (number, None),
    };
    if !is_mantissa(mantissa, |c| c.is_ascii_digit()) || !exponent.is_none_or(is_exponent) {
        return None;
    }
    Some(Number::Decimal(format!(
        "{}{number}",
        if negative { "-" } else { "" }
    )))
}

/// The exception for a text that is no number, before its ends are trimmed.
pub fn not_a_number(given: &JString) -> Throwable {
    let text = given.trim().to_string();
    if text.is_empty() {
        return number_format("empty String");
    }
    let body = text.strip_prefix(['+', '-']).unwrap_or(&text);
    let hex = body.strip_prefix("0x").or(body.strip_prefix("0X"));
    let (body, radix) = hex.map_or((body, 10), |hex| (hex, 16));
    // Whatever comes after the second point.
    let start = body.split(|c: char| c != '.' && !c.is_digit(radix)).next();
    if start.is_some_and(|start| start.matches('.').count() > 1) {
        return number_format("multiple points");
    }
    number_format(
        JString::new("For input string: \"")
            .concat(given)
            .concat("\""),
    )
}

/// Digits with at most one point among them, and at least one digit.
fn is_mantissa(text: &str, digit: impl Fn(char) -> bool) -> bool {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    whole.len() + fraction.len() > 0 && whole.chars().chain(fraction.chars()).all(digit)
}

fn is_exponent(text: &str) -> bool {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

fn parse_hex(negative: bool, text: &str) -> Option<Hex> {
    let (mantissa, exponent) = text.split_once(['p', 'P'])?;
    if !is_mantissa(mantissa, |c| c.is_ascii_hexdigit()) || !is_exponent(exponent) {
        return None;
    }
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let (mut bits, mut more, mut power) = (0u64, false, -4 * fraction.len() as i64);
    for digit in whole.chars().chain(fraction.chars()) {
        let digit = digit.to_digit(16).map_or(0, u64::from);
        if bits >> 59 == 0 {
            bits = bits << 4 | digit;
        } else {
            more |= digit != 0;
            power += 4;
        }
    }
    // An exponent too long for an i64 is as good as the largest one.
    let far = if exponent.starts_with('-') {
        i64::MIN / 2
    } else {
        i64::MAX / 2
    };
    let exponent = exponent
        .parse::<i64>()
        .unwrap_or(far)
        .clamp(-far.abs(), far.abs());
    Some(Hex {
        negative,
        bits,
        more,
        power: power + exponent,
    })
}

impl Hex {
    /// The nearest number with `precision` bits whose last bit stands for
    /// no less than two to `lowest`, a half to the even one, without the
    /// sign. A `double` has 53 bits and -1074, a `float` 24 and -149.
    pub fn round(&self, precision: i64, lowest: i64) -> f64 {
        if self.bits == 0 {
            return 0.0;
        }
        let length = 64 - i64::from(self.bits.leading_zeros());
        let drop = (length - precision).max(lowest - self.power);
        let (mut bits, mut power) = (self.bits, self.power);
        if drop > 0 {
            if drop > 64 {
                return 0.0;
            }
            let wide = u128::from(bits);
            let kept = (wide >> drop) as u64;
            let rest = wide & ((1 << drop) - 1);
            let half = 1u128 << (drop - 1);
            let up = rest > half || rest == half && (self.more || kept & 1 == 1);
            bits = kept + u64::from(up);
            power += drop;
        }
        // `bits` fits a double; two steps keep each factor in range.
        let power = power.clamp(-3000, 3000) as i32;
        let first = power.clamp(-1000, 1000);
        let mut value = bits as f64 * 2f64.powi(first);
        let mut left = power - first;
        while left != 0 {
            let step = left.clamp(-1000, 1000);
            value *= 2f64.powi(step);
            left -= step;
        }
        value
    }
}
