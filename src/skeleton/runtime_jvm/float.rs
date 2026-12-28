//! `java.lang.Float`: the static methods; `Float.valueOf(x)` is the value.

use super::decimal::{self, Number};
use super::{JString, Throwable};

/// `Float.MAX_VALUE`.
pub const MAX_VALUE: f32 = f32::MAX;
/// `Float.MIN_VALUE`: the smallest positive value.
pub const MIN_VALUE: f32 = f32::from_bits(1);
/// `Float.MIN_NORMAL`.
pub const MIN_NORMAL: f32 = f32::MIN_POSITIVE;
/// `Float.POSITIVE_INFINITY`.
pub const POSITIVE_INFINITY: f32 = f32::INFINITY;
/// `Float.NEGATIVE_INFINITY`.
pub const NEGATIVE_INFINITY: f32 = f32::NEG_INFINITY;
/// `Float.NaN`.
pub const NAN: f32 = f32::NAN;

/// `Float.toString(x)`, `String.valueOf(x)`, as JDK 19 and later write it:
/// `1.0`, `0.001`, `1.0E10`, `-0.0`, `NaN`, `Infinity`.
pub fn to_string(x: f32) -> JString {
    text(x).into()
}

pub(super) fn text(x: f32) -> String {
    let negative = x.is_sign_negative();
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if negative { "-Infinity" } else { "Infinity" }.into()
    } else if x == 0.0 {
        if negative { "-0.0" } else { "0.0" }.into()
    } else {
        decimal::java_text(negative, &decimal::shortest_float(x.abs()))
    }
}

/// `Float.parseFloat(s)`, `Float.valueOf(s)`: also ` 1.5 `, `.5`, `1.`,
/// `1e-3`, `1.5f`, `1.5d`, `NaN`, `-Infinity` and `0x1.8p3`; else
/// `NumberFormatException`. (`null` is a `NullPointerException` in Java.)
pub fn parse_float(s: impl Into<JString>) -> Result<f32, Throwable> {
    let trimmed = s.into().trim();
    if trimmed.length() == 0 {
        return Err(super::radix::number_format("empty String"));
    }
    let sign = |x: f32, negative: bool| if negative { -x } else { x };
    match decimal::parse(&trimmed.to_string()) {
        Some(Number::Decimal(text)) => Ok(text.parse().unwrap_or(f32::NAN)),
        Some(Number::NaN(_)) => Ok(f32::NAN),
        Some(Number::Infinity(negative)) => Ok(sign(f32::INFINITY, negative)),
        Some(Number::Hex(hex)) => Ok(sign(hex.round(24, -149) as f32, hex.negative)),
        None => Err(super::radix::number_format(
            JString::new("For input string: \"")
                .concat(trimmed)
                .concat("\""),
        )),
    }
}

/// `Float.compare(a, b)`, `a.compareTo(b)`: `-0.0` before `0.0`, `NaN`
/// last and equal to itself.
pub fn compare(a: f32, b: f32) -> i32 {
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        float_to_int_bits(a).cmp(&float_to_int_bits(b)) as i32
    }
}

/// `a.equals(b)` on two `Float`s: `NaN` equals `NaN`, `0.0` does not equal
/// `-0.0`. (`==` on two `float`s is Rust's.)
pub fn equals(a: f32, b: f32) -> bool {
    float_to_int_bits(a) == float_to_int_bits(b)
}

/// `Float.isNaN(x)`.
pub fn is_nan(x: f32) -> bool {
    x.is_nan()
}

/// `Float.isInfinite(x)`.
pub fn is_infinite(x: f32) -> bool {
    x.is_infinite()
}

/// `Float.isFinite(x)`.
pub fn is_finite(x: f32) -> bool {
    x.is_finite()
}

/// `Float.floatToIntBits(x)`: one value for every `NaN`.
pub fn float_to_int_bits(x: f32) -> i32 {
    if x.is_nan() {
        0x7fc0_0000
    } else {
        x.to_bits() as i32
    }
}

/// `Float.intBitsToFloat(bits)`.
pub fn int_bits_to_float(bits: i32) -> f32 {
    f32::from_bits(bits as u32)
}
