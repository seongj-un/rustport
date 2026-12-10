//! Go's `math`: constants and the functions with Go's own results.
//! `Max`, `Min`, `Pow`, `Log`, `Log10` and `Log2` follow Go's code, which
//! is not always the correctly rounded value Rust's methods give (Go's
//! `Log(3)` is 1.0986122886681096); `Floor`, `Ceil`, `Trunc`, `Round`
//! (half away from zero), `Sqrt`, `Abs` and `Mod` are exact in both.
//! `Exp` is the system's correctly rounded `exp`; Go's amd64 assembly may
//! differ from it in the last bit for some inputs (a known difference).

pub const E: f64 = std::f64::consts::E;
pub const PI: f64 = std::f64::consts::PI;
pub const LN2: f64 = std::f64::consts::LN_2;
pub const LN10: f64 = std::f64::consts::LN_10;
pub const MAX_FLOAT64: f64 = f64::MAX;
pub const SMALLEST_NONZERO_FLOAT64: f64 = f64::from_bits(1);
pub const MAX_INT: i64 = i64::MAX;
pub const MIN_INT: i64 = i64::MIN;
pub const MAX_INT8: i64 = i8::MAX as i64;
pub const MIN_INT8: i64 = i8::MIN as i64;
pub const MAX_INT16: i64 = i16::MAX as i64;
pub const MIN_INT16: i64 = i16::MIN as i64;
pub const MAX_INT32: i64 = i32::MAX as i64;
pub const MIN_INT32: i64 = i32::MIN as i64;
pub const MAX_INT64: i64 = i64::MAX;
pub const MIN_INT64: i64 = i64::MIN;
pub const MAX_UINT8: i64 = u8::MAX as i64;
pub const MAX_UINT16: i64 = u16::MAX as i64;
pub const MAX_UINT32: i64 = u32::MAX as i64;

/// `math.Inf(sign)`: +Inf for sign >= 0.
pub fn inf(sign: i64) -> f64 {
    if sign >= 0 {
        f64::INFINITY
    } else {
        f64::NEG_INFINITY
    }
}

/// `math.NaN()`.
pub fn nan() -> f64 {
    f64::NAN
}

/// `math.IsNaN(f)`.
pub fn is_nan(f: f64) -> bool {
    f.is_nan()
}

/// `math.IsInf(f, sign)`: either infinity for sign 0.
pub fn is_inf(f: f64, sign: i64) -> bool {
    (sign >= 0 && f == f64::INFINITY) || (sign <= 0 && f == f64::NEG_INFINITY)
}

/// `math.Signbit(x)`.
pub fn signbit(x: f64) -> bool {
    x.is_sign_negative()
}

pub fn abs(x: f64) -> f64 {
    x.abs()
}

pub fn floor(x: f64) -> f64 {
    x.floor()
}

pub fn ceil(x: f64) -> f64 {
    x.ceil()
}

pub fn trunc(x: f64) -> f64 {
    x.trunc()
}

/// `math.Round(x)`: half away from zero.
pub fn round(x: f64) -> f64 {
    x.round()
}

pub fn sqrt(x: f64) -> f64 {
    x.sqrt()
}

pub fn exp(x: f64) -> f64 {
    x.exp()
}

/// `math.Log(x)`: Go's FDLIBM algorithm (its amd64 assembly computes the
/// same steps), which is not always the correctly rounded value of
/// `f64::ln` (`Log(3)` is 1.0986122886681096).
#[allow(clippy::excessive_precision)]
pub fn log(x: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const L1: f64 = 6.666666666666735130e-01;
    const L2: f64 = 3.999999999940941908e-01;
    const L3: f64 = 2.857142874366239149e-01;
    const L4: f64 = 2.222219843214978396e-01;
    const L5: f64 = 1.818357216161805012e-01;
    const L6: f64 = 1.531383769920937332e-01;
    const L7: f64 = 1.479819860511658591e-01;
    if x.is_nan() || x == f64::INFINITY {
        return x;
    }
    if x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    let (mut f1, mut ki) = frexp(x);
    if f1 < std::f64::consts::FRAC_1_SQRT_2 {
        f1 *= 2.0;
        ki -= 1;
    }
    let f = f1 - 1.0;
    let k = ki as f64;
    let s = f / (2.0 + f);
    let s2 = s * s;
    let s4 = s2 * s2;
    let t1 = s2 * (L1 + s4 * (L3 + s4 * (L5 + s4 * L7)));
    let t2 = s4 * (L2 + s4 * (L4 + s4 * L6));
    let r = t1 + t2;
    let hfsq = 0.5 * f * f;
    k * LN2_HI - ((hfsq - (s * (hfsq + r) + k * LN2_LO)) - f)
}

/// `math.Mod(x, y)`: the remainder with the sign of `x`.
pub fn mod_(x: f64, y: f64) -> f64 {
    x % y
}

/// `math.Log10(x)`: Go's `Log(x) * (1/Ln10)`, the constant rounded once.
pub fn log10(x: f64) -> f64 {
    log(x) * std::f64::consts::LOG10_E
}

/// `math.Log2(x)`: exact for powers of two, else Go's formula.
pub fn log2(x: f64) -> f64 {
    let (frac, exp) = frexp(x);
    if frac == 0.5 {
        return (exp - 1) as f64;
    }
    log(frac) * std::f64::consts::LOG2_E + exp as f64
}

/// `math.Max(x, y)`: +Inf wins, then NaN; 0 over -0.
pub fn max(x: f64, y: f64) -> f64 {
    if x == f64::INFINITY || y == f64::INFINITY {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 && x == y {
        return if x.is_sign_negative() { y } else { x };
    }
    if x > y { x } else { y }
}

/// `math.Min(x, y)`: -Inf wins, then NaN; -0 under 0.
pub fn min(x: f64, y: f64) -> f64 {
    if x == f64::NEG_INFINITY || y == f64::NEG_INFINITY {
        return f64::NEG_INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 && x == y {
        return if x.is_sign_negative() { x } else { y };
    }
    if x < y { x } else { y }
}

/// `math.Frexp(f)`: `frac × 2^exp` with `frac` in [0.5, 1).
pub fn frexp(f: f64) -> (f64, i64) {
    if f == 0.0 || f.is_infinite() || f.is_nan() {
        return (f, 0);
    }
    let (f, mut exp) = if f.abs() < f64::MIN_POSITIVE {
        (f * (1u64 << 52) as f64, -52)
    } else {
        (f, 0)
    };
    let mut x = f.to_bits();
    exp += ((x >> 52) & 0x7FF) as i64 - 1023 + 1;
    x &= !(0x7FF << 52);
    x |= ((-1i64 + 1023) as u64) << 52;
    (f64::from_bits(x), exp)
}

/// `math.Ldexp(frac, exp)`: `frac × 2^exp`, rounding a subnormal result
/// as Go does.
pub fn ldexp(frac: f64, exp: i64) -> f64 {
    if frac == 0.0 || frac.is_infinite() || frac.is_nan() {
        return frac;
    }
    let (frac, e) = if frac.abs() < f64::MIN_POSITIVE {
        (frac * (1u64 << 52) as f64, -52)
    } else {
        (frac, 0)
    };
    let mut exp = exp + e;
    let mut x = frac.to_bits();
    exp += ((x >> 52) & 0x7FF) as i64 - 1023;
    if exp < -1075 {
        return 0f64.copysign(frac);
    }
    if exp > 1023 {
        return if frac < 0.0 {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let mut m = 1.0;
    if exp < -1022 {
        exp += 53;
        m = 1.0 / (1u64 << 53) as f64;
    }
    x &= !(0x7FF << 52);
    x |= ((exp + 1023) as u64) << 52;
    m * f64::from_bits(x)
}

/// `math.Modf(f)`: integer and fraction parts, both with the sign of `f`.
pub fn modf(f: f64) -> (f64, f64) {
    if f < 1.0 {
        if f < 0.0 {
            let (i, fr) = modf(-f);
            return (-i, -fr);
        }
        if f == 0.0 {
            return (f, f);
        }
        return (0.0, f);
    }
    let int = f.trunc();
    (int, f - int)
}

fn is_odd_int(x: f64) -> bool {
    if x.abs() >= (1u64 << 53) as f64 {
        return false;
    }
    let (xi, xf) = modf(x);
    xf == 0.0 && (xi as i64) & 1 == 1
}

/// `math.Pow(x, y)`: Go's algorithm (repeated squaring for the integer
/// part of `y`, `Exp(yf × Log(x))` for the rest).
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if y == 1.0 {
        return x;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 {
        if y < 0.0 {
            if x.is_sign_negative() && is_odd_int(y) {
                return f64::NEG_INFINITY;
            }
            return f64::INFINITY;
        }
        if x.is_sign_negative() && is_odd_int(y) {
            return x;
        }
        return 0.0;
    }
    if y.is_infinite() {
        if x == -1.0 {
            return 1.0;
        }
        if (x.abs() < 1.0) == (y > 0.0) {
            return 0.0;
        }
        return f64::INFINITY;
    }
    if x.is_infinite() {
        if x < 0.0 {
            return pow(1.0 / x, -y);
        }
        return if y < 0.0 { 0.0 } else { f64::INFINITY };
    }
    if y == 0.5 {
        return x.sqrt();
    }
    if y == -0.5 {
        return 1.0 / x.sqrt();
    }
    let (mut yi, mut yf) = modf(y.abs());
    if yf != 0.0 && x < 0.0 {
        return f64::NAN;
    }
    if yi >= (1u64 << 63) as f64 {
        if x == -1.0 {
            return 1.0;
        }
        if (x.abs() < 1.0) == (y > 0.0) {
            return 0.0;
        }
        return f64::INFINITY;
    }
    let mut a1 = 1.0;
    let mut ae: i64 = 0;
    if yf != 0.0 {
        if yf > 0.5 {
            yf -= 1.0;
            yi += 1.0;
        }
        a1 = exp(yf * log(x));
    }
    let (mut x1, mut xe) = frexp(x);
    let mut i = yi as i64;
    while i != 0 {
        if !(-(1 << 12)..=(1 << 12)).contains(&xe) {
            ae += xe;
            break;
        }
        if i & 1 == 1 {
            a1 *= x1;
            ae += xe;
        }
        x1 *= x1;
        xe <<= 1;
        if x1 < 0.5 {
            x1 += x1;
            xe -= 1;
        }
        i >>= 1;
    }
    if y < 0.0 {
        a1 = 1.0 / a1;
        ae = -ae;
    }
    ldexp(a1, ae)
}
