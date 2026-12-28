//! `java.lang.Math`, the part whose results are fixed: whole numbers, and of
//! `double` what is exact or correctly rounded.
//!
//! `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh`,
//! `tanh`, `exp`, `expm1`, `log`, `log10`, `log1p`, `cbrt` and `hypot` are
//! not here: the JDK may be off by one or two units in the last place, by
//! its own code for each processor, and Rust's functions are off elsewhere.
//! [`pow`] is here for the arguments whose result is known.

use super::Throwable;

/// `int` (`i32`) or `long` (`i64`).
pub trait Int: Num + Ord + std::fmt::Display {
    const ZERO: Self;
    const MIN: Self;
    /// The largest and smallest value as `i128`, with the type's name.
    const NAME: &'static str;
    fn wide(self) -> i128;
    /// The value when it is in range.
    fn narrow(value: i128) -> Option<Self>;
    fn wrapping_div(self, other: Self) -> Self;
    fn wrapping_rem(self, other: Self) -> Self;
    /// The low 32 bits, for a shift distance.
    fn low_bits(self) -> u32;
    fn shift_left(self, n: u32) -> Self;
    fn shift_right(self, n: u32) -> Self;
    fn shift_right_zeros(self, n: u32) -> Self;
}

/// A type with `Math.abs`, `Math.max` and `Math.min`: `int`, `long`,
/// `float` or `double`.
pub trait Num: Copy {
    fn abs_value(self) -> Self;
    fn larger(self, other: Self) -> Self;
    fn smaller(self, other: Self) -> Self;
}

macro_rules! int {
    ($t:ty, $u:ty, $name:expr) => {
        impl Int for $t {
            const ZERO: $t = 0;
            const MIN: $t = <$t>::MIN;
            const NAME: &'static str = $name;
            fn wide(self) -> i128 {
                self.into()
            }
            fn narrow(value: i128) -> Option<$t> {
                value.try_into().ok()
            }
            fn wrapping_div(self, other: $t) -> $t {
                <$t>::wrapping_div(self, other)
            }
            fn wrapping_rem(self, other: $t) -> $t {
                <$t>::wrapping_rem(self, other)
            }
            fn low_bits(self) -> u32 {
                self as u32
            }
            fn shift_left(self, n: u32) -> $t {
                self.wrapping_shl(n)
            }
            fn shift_right(self, n: u32) -> $t {
                self.wrapping_shr(n)
            }
            fn shift_right_zeros(self, n: u32) -> $t {
                (self as $u).wrapping_shr(n) as $t
            }
        }

        impl Num for $t {
            fn abs_value(self) -> $t {
                self.wrapping_abs()
            }
            fn larger(self, other: $t) -> $t {
                Ord::max(self, other)
            }
            fn smaller(self, other: $t) -> $t {
                Ord::min(self, other)
            }
        }
    };
}

int!(i32, u32, "Integer");
int!(i64, u64, "Long");

/// `ArithmeticException: / by zero`.
pub(super) fn by_zero() -> Throwable {
    Throwable::new("java.lang.ArithmeticException", "/ by zero")
}

/// The value, or `ArithmeticException: integer overflow` (`long overflow`).
fn exact<T: Int>(value: i128) -> Result<T, Throwable> {
    T::narrow(value).ok_or_else(|| {
        let kind = if T::NAME == "Long" { "long" } else { "integer" };
        Throwable::new("java.lang.ArithmeticException", format!("{kind} overflow"))
    })
}

/// `Math.addExact(a, b)`: `ArithmeticException: integer overflow` or `long
/// overflow`, as for all of these.
pub fn add_exact<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    exact(a.wide() + b.wide())
}

/// `Math.subtractExact(a, b)`.
pub fn subtract_exact<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    exact(a.wide() - b.wide())
}

/// `Math.multiplyExact(a, b)`.
pub fn multiply_exact<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    exact(a.wide() * b.wide())
}

/// `Math.incrementExact(a)`.
pub fn increment_exact<T: Int>(a: T) -> Result<T, Throwable> {
    exact(a.wide() + 1)
}

/// `Math.decrementExact(a)`.
pub fn decrement_exact<T: Int>(a: T) -> Result<T, Throwable> {
    exact(a.wide() - 1)
}

/// `Math.negateExact(a)`.
pub fn negate_exact<T: Int>(a: T) -> Result<T, Throwable> {
    exact(-a.wide())
}

/// `Math.absExact(a)`.
pub fn abs_exact<T: Int>(a: T) -> Result<T, Throwable> {
    if a == T::MIN {
        return Err(Throwable::new(
            "java.lang.ArithmeticException",
            format!(
                "Overflow to represent absolute value of {}.MIN_VALUE",
                T::NAME
            ),
        ));
    }
    Ok(a.abs_value())
}

/// `Math.toIntExact(a)`.
pub fn to_int_exact(a: i64) -> Result<i32, Throwable> {
    exact(a.wide())
}

/// `Math.floorDiv(a, b)`: toward negative infinity. For `(long, int)` give
/// `b as i64`.
pub fn floor_div<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    let (q, r) = (super::div(a, b)?, super::rem(a, b)?);
    let down = r != T::ZERO && (r < T::ZERO) != (b < T::ZERO);
    // A quotient with a remainder is never at the end of the range.
    Ok(T::narrow(q.wide() - i128::from(down)).unwrap_or(q))
}

/// `Math.floorMod(a, b)`: the sign of `b`. For `(long, int)` give `b as
/// i64`, and the result is an `int`: `as i32`.
pub fn floor_mod<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    let r = super::rem(a, b)?;
    let add = r != T::ZERO && (r < T::ZERO) != (b < T::ZERO);
    let sum = if add { r.wide() + b.wide() } else { r.wide() };
    Ok(T::narrow(sum).unwrap_or(r))
}

/// `Math.ceilDiv(a, b)`: toward positive infinity.
pub fn ceil_div<T: Int>(a: T, b: T) -> Result<T, Throwable> {
    let (q, r) = (super::div(a, b)?, super::rem(a, b)?);
    let up = r != T::ZERO && (r < T::ZERO) == (b < T::ZERO);
    Ok(T::narrow(q.wide() + i128::from(up)).unwrap_or(q))
}

macro_rules! float {
    ($t:ty) => {
        impl Num for $t {
            fn abs_value(self) -> $t {
                self.abs()
            }
            fn larger(self, other: $t) -> $t {
                if self.is_nan() || self > other || self == other && other.is_sign_negative() {
                    self
                } else {
                    other
                }
            }
            fn smaller(self, other: $t) -> $t {
                if self.is_nan() || self < other || self == other && self.is_sign_negative() {
                    self
                } else {
                    other
                }
            }
        }

        impl Real for $t {
            fn sign(self) -> $t {
                if self.is_nan() || self == 0.0 {
                    self
                } else {
                    self.signum()
                }
            }
        }
    };
}

/// `float` or `double`.
pub trait Real: Num {
    fn sign(self) -> Self;
}

float!(f32);
float!(f64);

/// `Math.PI`.
pub const PI: f64 = std::f64::consts::PI;
/// `Math.E`.
pub const E: f64 = std::f64::consts::E;

/// `Math.round(x)` of a `double`: a half goes up (`-2.5` gives -2), 0 for
/// `NaN`, the nearest end of `long` when out of range.
pub fn round(x: f64) -> i64 {
    let down = x.floor();
    if x - down >= 0.5 {
        (down + 1.0) as i64
    } else {
        down as i64
    }
}

/// `Math.round(x)` of a `float`, which gives an `int`.
pub fn round_float(x: f32) -> i32 {
    round(x.into()).clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

/// `Math.rint(x)`: a half goes to the even neighbour.
pub fn rint(x: f64) -> f64 {
    x.round_ties_even()
}

/// `Math.floor(x)`.
pub fn floor(x: f64) -> f64 {
    x.floor()
}

/// `Math.ceil(x)`.
pub fn ceil(x: f64) -> f64 {
    x.ceil()
}

/// `Math.sqrt(x)`.
pub fn sqrt(x: f64) -> f64 {
    x.sqrt()
}

/// `Math.signum(x)`: 1.0, -1.0, or `x` for the zeros and `NaN`.
pub fn signum<T: Real>(x: T) -> T {
    x.sign()
}

/// `Math.toRadians(x)`.
pub fn to_radians(x: f64) -> f64 {
    x * 0.017453292519943295
}

/// `Math.toDegrees(x)`.
pub fn to_degrees(x: f64) -> f64 {
    x * 57.29577951308232
}

/// `Math.pow(a, b)` where the result is known: 0, infinities and `NaN`, `b`
/// 0, 1 or 2 (`a * a`), and two whole numbers whose power is a `double`
/// exactly (`pow(2, 10)`, `pow(10, 22)`, `pow(2, -3)`). Any other one, as
/// `pow(1.05, 10)` or `pow(10, 23)`, stops the program with a message: the
/// JDK's last digit is not known here.
pub fn pow(a: f64, b: f64) -> f64 {
    if b == 0.0 {
        return 1.0;
    }
    if b == 1.0 {
        return a;
    }
    if b == 2.0 {
        return a * a;
    }
    if a.is_nan() || b.is_nan() || b.is_infinite() && a.abs() == 1.0 {
        return f64::NAN;
    }
    let whole = |x: f64| x == x.trunc();
    if a == 0.0 || a.is_infinite() || b.is_infinite() || a < 0.0 && !whole(b) {
        // The standard fixes these for every `pow`.
        return a.powf(b);
    }
    if whole(a) && whole(b) {
        if let Some(value) = exact_power(a, b) {
            return value;
        }
    }
    super::unsupported(&format!(
        "Math.pow({}, {})",
        super::double::text(a),
        super::double::text(b)
    ))
}

/// `a` to `b`, both whole and `a` not 0, when a double holds it exactly.
fn exact_power(a: f64, b: f64) -> Option<f64> {
    // |a| as an odd number times a power of two.
    let mut odd = a.abs();
    let mut twos = 0.0;
    while odd % 2.0 == 0.0 {
        odd /= 2.0;
        twos += 1.0;
    }
    let mut value = 1.0;
    if odd > 1.0 {
        if b < 0.0 || b > 34.0 {
            return None;
        }
        for _ in 0..b as i32 {
            value *= odd;
            // Past 2^53 an odd number is no double.
            if value > 9_007_199_254_740_992.0 {
                return None;
            }
        }
    }
    let power = twos * b;
    if !(-1074.0..=1023.0).contains(&(power + value.log2().floor())) {
        return None;
    }
    // In two steps, so that neither factor leaves the range.
    let half = (power / 2.0).trunc();
    let value = value * 2f64.powi(half as i32) * 2f64.powi((power - half) as i32);
    Some(if a < 0.0 && b % 2.0 != 0.0 {
        -value
    } else {
        value
    })
}

/// `Math.abs(a)`: `MIN_VALUE` of `int` and `long` stays negative.
pub fn abs<T: Num>(a: T) -> T {
    a.abs_value()
}

/// `Math.max(a, b)`.
pub fn max<T: Num>(a: T, b: T) -> T {
    a.larger(b)
}

/// `Math.min(a, b)`.
pub fn min<T: Num>(a: T, b: T) -> T {
    a.smaller(b)
}
