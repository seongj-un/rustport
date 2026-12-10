//! Go's `cmp` and the order of its `cmp.Ordered` types, which `slices`
//! and `sort` use: integers and strings in their usual order (strings
//! bytewise), floating point numbers with NaN before every number and
//! equal to NaN, and -0.0 equal to 0.0.

use std::cmp::Ordering;

/// A type of Go's `cmp.Ordered`.
pub trait Ordered: Clone {
    /// `cmp.Compare(self, other)` as an `Ordering`.
    fn go_cmp(&self, other: &Self) -> Ordering;

    /// Go's builtin `max(self, other)`.
    fn go_max(&self, other: &Self) -> Self {
        if other.go_cmp(self) == Ordering::Greater {
            other.clone()
        } else {
            self.clone()
        }
    }

    /// Go's builtin `min(self, other)`.
    fn go_min(&self, other: &Self) -> Self {
        if other.go_cmp(self) == Ordering::Less {
            other.clone()
        } else {
            self.clone()
        }
    }

    /// Whether the value is a NaN (never, but for floats).
    fn go_is_nan(&self) -> bool {
        false
    }
}

macro_rules! ordered_int {
    ($($t:ty),*) => {$(
        impl Ordered for $t {
            fn go_cmp(&self, other: &Self) -> Ordering {
                self.cmp(other)
            }
        }
    )*};
}

ordered_int!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl Ordered for String {
    fn go_cmp(&self, other: &Self) -> Ordering {
        self.as_bytes().cmp(other.as_bytes())
    }
}

impl Ordered for &str {
    fn go_cmp(&self, other: &Self) -> Ordering {
        self.as_bytes().cmp(other.as_bytes())
    }
}

macro_rules! ordered_float {
    ($($t:ty),*) => {$(
        impl Ordered for $t {
            fn go_cmp(&self, other: &Self) -> Ordering {
                match (self.is_nan(), other.is_nan()) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    _ => self.partial_cmp(other).unwrap_or(Ordering::Equal),
                }
            }

            /// Go's `max`: NaN if either is NaN; 0.0 over -0.0.
            fn go_max(&self, other: &Self) -> Self {
                if self.is_nan() || other.is_nan() {
                    return <$t>::NAN;
                }
                if *self == 0.0 && *other == 0.0 {
                    return if self.is_sign_negative() { *other } else { *self };
                }
                if other > self { *other } else { *self }
            }

            /// Go's `min`: NaN if either is NaN; -0.0 under 0.0.
            fn go_min(&self, other: &Self) -> Self {
                if self.is_nan() || other.is_nan() {
                    return <$t>::NAN;
                }
                if *self == 0.0 && *other == 0.0 {
                    return if self.is_sign_negative() { *self } else { *other };
                }
                if other < self { *other } else { *self }
            }

            fn go_is_nan(&self) -> bool {
                self.is_nan()
            }
        }
    )*};
}

ordered_float!(f32, f64);

/// `cmp.Compare(a, b)`: -1, 0 or 1.
pub fn compare<T: Ordered>(a: &T, b: &T) -> i64 {
    match a.go_cmp(b) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

/// `cmp.Less(a, b)`.
pub fn less<T: Ordered>(a: &T, b: &T) -> bool {
    a.go_cmp(b) == Ordering::Less
}
