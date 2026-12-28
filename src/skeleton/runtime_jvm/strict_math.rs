//! `java.lang.StrictMath`: the functions whose last digit Java fixes. They
//! are those of fdlibm, the C library by Sun; Rust's own may differ from
//! them in the last digit.
//!
//! [`log`] follows `e_log.c` of fdlibm 5.3, which carries this notice:
//!
//! ```text
//! Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//!
//! Developed at SunSoft, a Sun Microsystems, Inc. business.
//! Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice
//! is preserved.
//! ```

/// `StrictMath.log(x)`.
pub fn log(x: f64) -> f64 {
    // The two parts of ln 2, and the coefficients of the polynomial.
    const LN2_HIGH: f64 = f64::from_bits(0x3fe6_2e42_fee0_0000);
    const LN2_LOW: f64 = f64::from_bits(0x3dea_39ef_3579_3c76);
    const LG1: f64 = f64::from_bits(0x3fe5_5555_5555_5593);
    const LG2: f64 = f64::from_bits(0x3fd9_9999_9997_fa04);
    const LG3: f64 = f64::from_bits(0x3fd2_4924_9422_9359);
    const LG4: f64 = f64::from_bits(0x3fcc_71c5_1d8e_78af);
    const LG5: f64 = f64::from_bits(0x3fc7_4664_96cb_03de);
    const LG6: f64 = f64::from_bits(0x3fc3_9a09_d078_c69f);
    const LG7: f64 = f64::from_bits(0x3fc2_f112_df3e_5244);

    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == f64::INFINITY {
        return x;
    }
    // x is 2^k * (1 + f), with 1 + f between sqrt(2) / 2 and sqrt(2).
    let two54 = (1u64 << 54) as f64;
    let (x, mut k) = if x < f64::MIN_POSITIVE {
        (x * two54, -54)
    } else {
        (x, 0)
    };
    let high = (x.to_bits() >> 32) as i32;
    let low = x.to_bits() & 0xffff_ffff;
    k += (high >> 20) - 1023;
    let high = high & 0xf_ffff;
    let carry = (high + 0x9_5f64) & 0x10_0000;
    k += carry >> 20;
    let top = (high | (carry ^ 0x3ff0_0000)) as u64;
    let f = f64::from_bits(top << 32 | low) - 1.0;
    let k = f64::from(k);
    if 0xf_ffff & (2 + high) < 3 {
        // |f| < 2^-20
        if f == 0.0 {
            return if k == 0.0 {
                0.0
            } else {
                k * LN2_HIGH + k * LN2_LOW
            };
        }
        let r = f * f * (0.5 - (1.0 / 3.0) * f);
        return if k == 0.0 {
            f - r
        } else {
            k * LN2_HIGH - ((r - k * LN2_LOW) - f)
        };
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    if (high - 0x6_147a) | (0x6_b851 - high) > 0 {
        let half = 0.5 * f * f;
        if k == 0.0 {
            f - (half - s * (half + r))
        } else {
            k * LN2_HIGH - ((half - (s * (half + r) + k * LN2_LOW)) - f)
        }
    } else if k == 0.0 {
        f - s * (f - r)
    } else {
        k * LN2_HIGH - ((s * (f - r) - k * LN2_LOW) - f)
    }
}
