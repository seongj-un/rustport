//! `java.util.Random` with a seed.

use std::cell::Cell;
use std::rc::Rc;

use super::object::identity_methods;
use super::{JString, Object, Throwable, identity_text, strict_math};

/// A Java `Random` made with a seed: the same numbers in the same order.
/// Copies are the same one, and take turns. (One without a seed gives other
/// numbers in every run, so there is none here.)
#[derive(Debug, Clone)]
pub struct Random(Rc<State>);

#[derive(Debug)]
struct State {
    /// 48 bits.
    seed: Cell<u64>,
    /// `nextGaussian` makes two at a time and keeps one.
    gaussian: Cell<Option<f64>>,
}

const MULTIPLIER: u64 = 0x5_DEEC_E66D;
const MASK: u64 = (1 << 48) - 1;

fn first_state(seed: i64) -> u64 {
    (seed as u64 ^ MULTIPLIER) & MASK
}

fn illegal(message: &str) -> Throwable {
    Throwable::new("java.lang.IllegalArgumentException", message)
}

impl Random {
    /// `new Random(seed)`.
    pub fn new(seed: i64) -> Random {
        Random(Rc::new(State {
            seed: Cell::new(first_state(seed)),
            gaussian: Cell::new(None),
        }))
    }

    /// `r == other`: the same generator.
    pub fn same(&self, other: &Random) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// `r.setSeed(seed)`.
    pub fn set_seed(&self, seed: i64) {
        self.0.seed.set(first_state(seed));
        self.0.gaussian.set(None);
    }

    /// The upper `bits` of the next 32.
    fn next(&self, bits: u32) -> i32 {
        let seed = self.0.seed.get().wrapping_mul(MULTIPLIER);
        let seed = seed.wrapping_add(0xB) & MASK;
        self.0.seed.set(seed);
        (seed >> (48 - bits)) as i32
    }

    /// `r.nextInt()`.
    pub fn next_int(&self) -> i32 {
        self.next(32)
    }

    /// `r.nextInt(bound)`: from 0 up to but not including `bound`.
    pub fn next_int_below(&self, bound: i32) -> Result<i32, Throwable> {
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
    pub fn next_int_in(&self, origin: i32, bound: i32) -> Result<i32, Throwable> {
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
    pub fn next_long(&self) -> i64 {
        let high = i64::from(self.next(32)) << 32;
        high.wrapping_add(self.next(32).into())
    }

    /// `r.nextLong(bound)`: from 0 up to but not including `bound`.
    pub fn next_long_below(&self, bound: i64) -> Result<i64, Throwable> {
        if bound <= 0 {
            return Err(illegal("bound must be positive"));
        }
        self.next_long_in(0, bound)
    }

    /// `r.nextLong(origin, bound)`: from `origin` up to but not including
    /// `bound`.
    pub fn next_long_in(&self, origin: i64, bound: i64) -> Result<i64, Throwable> {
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
    pub fn next_double(&self) -> f64 {
        let high = i64::from(self.next(26)) << 27;
        (high + i64::from(self.next(27))) as f64 / (1u64 << 53) as f64
    }

    /// `r.nextDouble(bound)`.
    pub fn next_double_below(&self, bound: f64) -> Result<f64, Throwable> {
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
    pub fn next_double_in(&self, origin: f64, bound: f64) -> Result<f64, Throwable> {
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
    pub fn next_float(&self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    /// `r.nextBoolean()`.
    pub fn next_boolean(&self) -> bool {
        self.next(1) != 0
    }

    /// `r.nextGaussian()`.
    pub fn next_gaussian(&self) -> f64 {
        if let Some(kept) = self.0.gaussian.take() {
            return kept;
        }
        // The polar method, as the documentation of `Random` gives it.
        loop {
            let a = 2.0 * self.next_double() - 1.0;
            let b = 2.0 * self.next_double() - 1.0;
            let s = a * a + b * b;
            if s < 1.0 && s != 0.0 {
                let factor = (-2.0 * strict_math::log(s) / s).sqrt();
                self.0.gaussian.set(Some(b * factor));
                return a * factor;
            }
        }
    }
}

/// A generator equals only itself.
impl Object for Random {
    identity_methods!("java.util.Random");

    fn to_jstring(&self) -> JString {
        identity_text(self.class_name())
    }
}
