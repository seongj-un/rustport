//! `java.lang.Double`: the static methods; `Double.valueOf(x)` is the value.

use super::decimal::{self, Number};
use super::{JString, Throwable};

/// `Double.MAX_VALUE`.
pub const MAX_VALUE: f64 = f64::MAX;
/// `Double.MIN_VALUE`: the smallest positive value.
pub const MIN_VALUE: f64 = f64::from_bits(1);
/// `Double.MIN_NORMAL`.
pub const MIN_NORMAL: f64 = f64::MIN_POSITIVE;
/// `Double.POSITIVE_INFINITY`.
pub const POSITIVE_INFINITY: f64 = f64::INFINITY;
/// `Double.NEGATIVE_INFINITY`.
pub const NEGATIVE_INFINITY: f64 = f64::NEG_INFINITY;
/// `Double.NaN`.
pub const NAN: f64 = f64::NAN;

/// `Double.toString(x)`, `String.valueOf(x)`, as JDK 19 and later write it:
/// `1.0`, `0.001`, `1.0E10`, `-0.0`, `NaN`, `Infinity`.
pub fn to_string(x: f64) -> JString {
    text(x).into()
}

pub(super) fn text(x: f64) -> String {
    let negative = x.is_sign_negative();
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if negative { "-Infinity" } else { "Infinity" }.into()
    } else if x == 0.0 {
        if negative { "-0.0" } else { "0.0" }.into()
    } else {
        decimal::java_text(negative, &decimal::shortest(x.abs()))
    }
}

/// `Double.parseDouble(s)`, `Double.valueOf(s)`: also ` 1.5 `, `.5`, `1.`,
/// `1e-3`, `1.5f`, `1.5d`, `NaN`, `-Infinity` and `0x1.8p3`; else
/// `NumberFormatException`. (`null` is a `NullPointerException` in Java.)
pub fn parse_double(s: impl Into<JString>) -> Result<f64, Throwable> {
    let trimmed = s.into().trim();
    if trimmed.length() == 0 {
        return Err(super::radix::number_format("empty String"));
    }
    let sign = |x: f64, negative: bool| if negative { -x } else { x };
    match decimal::parse(&trimmed.to_string()) {
        Some(Number::Decimal(text)) => Ok(text.parse().unwrap_or(f64::NAN)),
        Some(Number::NaN(_)) => Ok(f64::NAN),
        Some(Number::Infinity(negative)) => Ok(sign(f64::INFINITY, negative)),
        Some(Number::Hex(hex)) => Ok(sign(hex.round(53, -1074), hex.negative)),
        None => Err(super::radix::number_format(
            JString::new("For input string: \"")
                .concat(trimmed)
                .concat("\""),
        )),
    }
}

/// `Double.compare(a, b)`, `a.compareTo(b)`: `-0.0` before `0.0`, `NaN`
/// last and equal to itself.
pub fn compare(a: f64, b: f64) -> i32 {
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        double_to_long_bits(a).cmp(&double_to_long_bits(b)) as i32
    }
}

/// `a.equals(b)` on two `Double`s: `NaN` equals `NaN`, `0.0` does not equal
/// `-0.0`. (`==` on two `double`s is Rust's.)
pub fn equals(a: f64, b: f64) -> bool {
    double_to_long_bits(a) == double_to_long_bits(b)
}

/// `Double.isNaN(x)`.
pub fn is_nan(x: f64) -> bool {
    x.is_nan()
}

/// `Double.isInfinite(x)`.
pub fn is_infinite(x: f64) -> bool {
    x.is_infinite()
}

/// `Double.isFinite(x)`.
pub fn is_finite(x: f64) -> bool {
    x.is_finite()
}

/// `Double.doubleToLongBits(x)`: one value for every `NaN`.
pub fn double_to_long_bits(x: f64) -> i64 {
    if x.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        x.to_bits() as i64
    }
}

/// `Double.longBitsToDouble(bits)`.
pub fn long_bits_to_double(bits: i64) -> f64 {
    f64::from_bits(bits as u64)
}
