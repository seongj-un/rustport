//! `java.util.Random` with a seed.

use super::{Throwable, strict_math};

/// A Java `Random` made with a seed: the same numbers in the same order.
/// (One without a seed gives others in every run, so there is none here.)
#[derive(Debug, Clone)]
pub struct Random {
    /// 48 bits.
    seed: u64,
    /// `nextGaussian` makes two at a time and keeps one.
    gaussian: Option<f64>,
}

const MULTIPLIER: u64 = 0x5_DEEC_E66D;
const MASK: u64 = (1 << 48) - 1;

fn illegal(message: &str) -> Throwable {
    Throwable::new("java.lang.IllegalArgumentException", message)
}

impl Random {
    /// `new Random(seed)`.
    pub fn new(seed: i64) -> Random {
        Random {
            seed: (seed as u64 ^ MULTIPLIER) & MASK,
            gaussian: None,
        }
    }

    /// `r.setSeed(seed)`.
    pub fn set_seed(&mut self, seed: i64) {
        *self = Random::new(seed);
    }

    /// The upper `bits` of the next 32.
    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self.seed.wrapping_mul(MULTIPLIER).wrapping_add(0xB) & MASK;
        (self.seed >> (48 - bits)) as i32
    }

    /// `r.nextInt()`.
    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `r.nextInt(bound)`: from 0 up to but not including `bound`.
    pub fn next_int_below(&mut self, bound: i32) -> Result<i32, Throwable> {
        if bound <= 0 {
            return Err(illegal("bound must be positive"));
        }
        if bound & (bound - 1) == 0 {
            return Ok(((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32);
        }
        loop {
            // Numbers past the last whole multiple of `bound` are not used.
            let bits = self.next(31);
            let value = bits % bound;
            if (bits - value).checked_add(bound - 1).is_some() {
                return Ok(value);
            }
        }
    }

    /// `r.nextInt(origin, bound)`: from `origin` up to but not including
    /// `bound`. With an `origin` of 0 it is not `nextInt(bound)`.
    pub fn next_int_in(&mut self, origin: i32, bound: i32) -> Result<i32, Throwable> {
        if origin >= bound {
            return Err(illegal("bound must be greater than origin"));
        }
        // Negative for more numbers than an `int` counts; 2^31 of them are
        // still a power of two.
        let range = bound.wrapping_sub(origin);
        let mut value = self.next_int();
        if range & range.wrapping_sub(1) == 0 {
            return Ok((value & range.wrapping_sub(1)).wrapping_add(origin));
        }
        if range < 0 {
            while !(origin..bound).contains(&value) {
                value = self.next_int();
            }
            return Ok(value);
        }
        let mut bits = super::ushr(value, 1);
        loop {
            let value = bits % range;
            if (bits - value).checked_add(range - 1).is_some() {
                return Ok(value + origin);
            }
            bits = super::ushr(self.next_int(), 1);
        }
    }

    /// `r.nextLong()`.
    pub fn next_long(&mut self) -> i64 {
        let high = i64::from(self.next(32)) << 32;
        high.wrapping_add(self.next(32).into())
    }

    /// `r.nextLong(bound)`: from 0 up to but not including `bound`.
    pub fn next_long_below(&mut self, bound: i64) -> Result<i64, Throwable> {
        if bound <= 0 {
            return Err(illegal("bound must be positive"));
        }
        self.next_long_in(0, bound)
    }

    /// `r.nextLong(origin, bound)`: from `origin` up to but not including
    /// `bound`.
    pub fn next_long_in(&mut self, origin: i64, bound: i64) -> Result<i64, Throwable> {
        if origin >= bound {
            return Err(illegal("bound must be greater than origin"));
        }
        let range = bound.wrapping_sub(origin);
        let mut value = self.next_long();
        if range & range.wrapping_sub(1) == 0 {
            return Ok((value & range.wrapping_sub(1)).wrapping_add(origin));
        }
        if range < 0 {
            while !(origin..bound).contains(&value) {
                value = self.next_long();
            }
            return Ok(value);
        }
        let mut bits = super::ushr(value, 1);
        loop {
            let value = bits % range;
            if (bits - value).checked_add(range - 1).is_some() {
                return Ok(value + origin);
            }
            bits = super::ushr(self.next_long(), 1);
        }
    }

    /// `r.nextDouble()`: from 0 up to but not including 1.
    pub fn next_double(&mut self) -> f64 {
        let high = i64::from(self.next(26)) << 27;
        (high + i64::from(self.next(27))) as f64 / (1u64 << 53) as f64
    }

    /// `r.nextDouble(bound)`.
    pub fn next_double_below(&mut self, bound: f64) -> Result<f64, Throwable> {
        if !(bound > 0.0 && bound < f64::INFINITY) {
            return Err(illegal("bound must be finite and positive"));
        }
        let value = self.next_double() * bound;
        Ok(if value < bound {
            value
        } else {
            bound.next_down()
        })
    }

    /// `r.nextDouble(origin, bound)`. A range wider than a `double` holds
    /// stops the program with a message.
    pub fn next_double_in(&mut self, origin: f64, bound: f64) -> Result<f64, Throwable> {
        if origin >= bound || origin.is_nan() || bound.is_nan() {
            return Err(illegal("bound must be greater than origin"));
        }
        let range = bound - origin;
        if range == f64::INFINITY {
            super::unsupported("nextDouble with so wide a range");
        }
        let value = self.next_double() * range + origin;
        Ok(if value < bound {
            value
        } else {
            bound.next_down()
        })
    }

    /// `r.nextFloat()`.
    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    /// `r.nextBoolean()`.
    pub fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }

    /// `r.nextGaussian()`.
    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(kept) = self.gaussian.take() {
            return kept;
        }
        // The polar method, as the documentation of `Random` gives it.
        loop {
            let a = 2.0 * self.next_double() - 1.0;
            let b = 2.0 * self.next_double() - 1.0;
            let s = a * a + b * b;
            if s < 1.0 && s != 0.0 {
                let factor = (-2.0 * strict_math::log(s) / s).sqrt();
                self.gaussian = Some(b * factor);
                return a * factor;
            }
        }
    }
}
