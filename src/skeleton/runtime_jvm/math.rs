//! `java.lang.Math`, the part whose results are fixed.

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
