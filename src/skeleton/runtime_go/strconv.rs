//! Go's `strconv`: integer and float parsing with Go's syntax and
//! `*strconv.NumError` messages, float formatting by Go's rules, and
//! quoting.
//!
//! Float digits come from Rust's formatting, which is exact: shortest
//! round-trip digits for precision -1 and correctly rounded digits
//! otherwise, the same digits Go's strconv picks.

use super::errors::{self, Error, ErrorValue};
use super::unicode;

/// `strconv.IntSize`.
pub const INT_SIZE: i64 = 64;

/// `strconv.ErrRange`.
pub fn err_range() -> Error {
    errors::sentinel("strconv.ErrRange", "value out of range")
}

/// `strconv.ErrSyntax`.
pub fn err_syntax() -> Error {
    errors::sentinel("strconv.ErrSyntax", "invalid syntax")
}

/// `*strconv.NumError`: `strconv.Atoi: parsing "x": invalid syntax`.
#[derive(Debug, Clone)]
pub struct NumError {
    /// The function: `Atoi`, `ParseInt`, `ParseFloat`.
    pub func: String,
    /// The input.
    pub num: String,
    pub err: Error,
}

impl ErrorValue for NumError {
    fn error(&self) -> String {
        format!(
            "strconv.{}: parsing {}: {}",
            self.func,
            quote(&self.num),
            self.err.error()
        )
    }
    fn unwrap(&self) -> Option<Error> {
        Some(self.err.clone())
    }
    fn type_name(&self) -> String {
        "*strconv.NumError".into()
    }
}

fn num_error(func: &str, num: &str, err: Error) -> Error {
    Error::new(NumError {
        func: func.into(),
        num: num.into(),
        err,
    })
}

fn syntax_error(func: &str, num: &str) -> Error {
    num_error(func, num, err_syntax())
}

fn range_error(func: &str, num: &str) -> Error {
    num_error(func, num, err_range())
}

fn lower(c: u8) -> u8 {
    c | 0x20
}

/// Go's `underscoreOK`: underscores only between digits (a base prefix
/// counts as a digit).
fn underscore_ok(s: &str) -> bool {
    let mut s = s.as_bytes();
    let mut saw = b'^';
    let mut i = 0;
    if !s.is_empty() && (s[0] == b'-' || s[0] == b'+') {
        s = &s[1..];
    }
    let mut hex = false;
    if s.len() >= 2 && s[0] == b'0' && matches!(lower(s[1]), b'b' | b'o' | b'x') {
        i = 2;
        saw = b'0';
        hex = lower(s[1]) == b'x';
    }
    while i < s.len() {
        let c = s[i];
        if c.is_ascii_digit() || (hex && (b'a'..=b'f').contains(&lower(c))) {
            saw = b'0';
        } else if c == b'_' {
            if saw != b'0' {
                return false;
            }
            saw = b'_';
        } else {
            if saw == b'_' {
                return false;
            }
            saw = b'!';
        }
        i += 1;
    }
    saw != b'_'
}

/// `strconv.ParseUint(s, base, bitSize)`.
pub fn parse_uint(s: &str, base: i64, bit_size: i64) -> Result<u64, Error> {
    parse_uint_as("ParseUint", s, base, bit_size).map_err(|(e, _)| e)
}

/// ParseUint, also giving the value Go returns with a range error.
fn parse_uint_as(func: &str, s0: &str, base: i64, bit_size: i64) -> Result<u64, (Error, u64)> {
    if s0.is_empty() {
        return Err((syntax_error(func, s0), 0));
    }
    let base0 = base == 0;
    let mut s = s0.as_bytes();
    let mut base = base;
    if (2..=36).contains(&base) {
    } else if base == 0 {
        base = 10;
        if s[0] == b'0' {
            if s.len() >= 3 && lower(s[1]) == b'b' {
                base = 2;
                s = &s[2..];
            } else if s.len() >= 3 && lower(s[1]) == b'o' {
                base = 8;
                s = &s[2..];
            } else if s.len() >= 3 && lower(s[1]) == b'x' {
                base = 16;
                s = &s[2..];
            } else {
                base = 8;
                s = &s[1..];
            }
        }
    } else {
        return Err((
            num_error(func, s0, errors::new(&format!("invalid base {base}"))),
            0,
        ));
    }
    let bit_size = if bit_size == 0 {
        INT_SIZE
    } else if !(0..=64).contains(&bit_size) {
        return Err((
            num_error(
                func,
                s0,
                errors::new(&format!("invalid bit size {bit_size}")),
            ),
            0,
        ));
    } else {
        bit_size
    };
    let cutoff = u64::MAX / base as u64 + 1;
    let max_val: u64 = if bit_size == 64 {
        u64::MAX
    } else {
        (1u64 << bit_size) - 1
    };
    let mut underscores = false;
    let mut n: u64 = 0;
    for &c in s {
        let d = if c == b'_' && base0 {
            underscores = true;
            continue;
        } else if c.is_ascii_digit() {
            c - b'0'
        } else if lower(c).is_ascii_lowercase() {
            lower(c) - b'a' + 10
        } else {
            return Err((syntax_error(func, s0), 0));
        };
        if d as i64 >= base {
            return Err((syntax_error(func, s0), 0));
        }
        if n >= cutoff {
            return Err((range_error(func, s0), max_val));
        }
        n *= base as u64;
        let n1 = n.wrapping_add(d as u64);
        if n1 < n || n1 > max_val {
            return Err((range_error(func, s0), max_val));
        }
        n = n1;
    }
    if underscores && !underscore_ok(s0) {
        return Err((syntax_error(func, s0), 0));
    }
    Ok(n)
}

/// `strconv.ParseInt(s, base, bitSize)`.
pub fn parse_int(s: &str, base: i64, bit_size: i64) -> Result<i64, Error> {
    parse_int_as("ParseInt", s, base, bit_size)
}

fn parse_int_as(func: &str, s0: &str, base: i64, bit_size: i64) -> Result<i64, Error> {
    if s0.is_empty() {
        return Err(syntax_error(func, s0));
    }
    let (neg, s) = match s0.as_bytes()[0] {
        b'+' => (false, &s0[1..]),
        b'-' => (true, &s0[1..]),
        _ => (false, s0),
    };
    let un = match parse_uint_as(func, s, base, bit_size) {
        Ok(v) => v,
        Err((e, v)) => {
            let is_range = e
                .downcast_ref::<NumError>()
                .is_some_and(|n| n.err.ptr_eq(&err_range()));
            if !is_range {
                // The message names the whole input, sign included.
                let inner = e
                    .downcast_ref::<NumError>()
                    .map(|n| n.err.clone())
                    .unwrap_or(e);
                return Err(num_error(func, s0, inner));
            }
            v
        }
    };
    let bit_size = if bit_size == 0 { INT_SIZE } else { bit_size };
    let cutoff: u64 = 1u64 << (bit_size - 1);
    if !neg && un >= cutoff {
        return Err(range_error(func, s0));
    }
    if neg && un > cutoff {
        return Err(range_error(func, s0));
    }
    let n = un as i64;
    Ok(if neg { n.wrapping_neg() } else { n })
}

/// `strconv.Atoi(s)`.
pub fn atoi(s: &str) -> Result<i64, Error> {
    let b = s.as_bytes();
    if !b.is_empty() && b.len() < 19 {
        let mut digits = b;
        if b[0] == b'-' || b[0] == b'+' {
            digits = &b[1..];
            if digits.is_empty() {
                return Err(syntax_error("Atoi", s));
            }
        }
        let mut n: i64 = 0;
        for &ch in digits {
            let d = ch.wrapping_sub(b'0');
            if d > 9 {
                return Err(syntax_error("Atoi", s));
            }
            n = n * 10 + d as i64;
        }
        return Ok(if b[0] == b'-' { -n } else { n });
    }
    parse_int_as("Atoi", s, 10, 0)
}

/// `strconv.Itoa(i)`.
pub fn itoa(i: i64) -> String {
    i.to_string()
}

const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// `strconv.FormatUint(i, base)`.
pub fn format_uint(i: u64, base: i64) -> String {
    assert!(
        (2..=36).contains(&base),
        "strconv: illegal AppendInt/FormatInt base"
    );
    if i == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    let mut i = i;
    while i > 0 {
        out.push(DIGITS[(i % base as u64) as usize]);
        i /= base as u64;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// `strconv.FormatInt(i, base)`.
pub fn format_int(i: i64, base: i64) -> String {
    if i < 0 {
        format!("-{}", format_uint(i.unsigned_abs(), base))
    } else {
        format_uint(i as u64, base)
    }
}

/// `strconv.FormatBool(b)`.
pub fn format_bool(b: bool) -> String {
    if b { "true".into() } else { "false".into() }
}

/// `strconv.ParseBool(str)`.
pub fn parse_bool(s: &str) -> Result<bool, Error> {
    match s {
        "1" | "t" | "T" | "true" | "TRUE" | "True" => Ok(true),
        "0" | "f" | "F" | "false" | "FALSE" | "False" => Ok(false),
        _ => Err(syntax_error("ParseBool", s)),
    }
}

/// The length of the common prefix of `s` and `prefix`, ignoring ASCII
/// case.
fn common_prefix_len_ignore_case(s: &[u8], prefix: &[u8]) -> usize {
    s.iter()
        .zip(prefix)
        .take_while(|(a, b)| lower(**a) == **b)
        .count()
}

/// Go's `special`: `inf`, `infinity` (signed) and `nan`.
fn special(s: &[u8]) -> Option<(f64, usize)> {
    if s.is_empty() {
        return None;
    }
    let (sign, nsign, rest) = match s[0] {
        b'+' => (1.0, 1, &s[1..]),
        b'-' => (-1.0, 1, &s[1..]),
        b'n' | b'N' => {
            if common_prefix_len_ignore_case(s, b"nan") == 3 {
                return Some((f64::NAN, 3));
            }
            return None;
        }
        b'i' | b'I' => (1.0, 0, s),
        _ => return None,
    };
    let mut n = common_prefix_len_ignore_case(rest, b"infinity");
    if 3 < n && n < 8 {
        n = 3;
    }
    if n == 3 || n == 8 {
        return Some((sign * f64::INFINITY, nsign + n));
    }
    None
}

/// A hexadecimal float (`0x1.8p3`): mantissa digits, an optional point,
/// and a binary exponent, which Go requires.
fn parse_hex_float(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let (neg, b) = match b.first() {
        Some(b'-') => (true, &b[1..]),
        Some(b'+') => (false, &b[1..]),
        _ => (false, b),
    };
    if b.len() < 3 || b[0] != b'0' || lower(b[1]) != b'x' {
        return None;
    }
    let b = &b[2..];
    let mut mant: u64 = 0;
    let mut exp: i64 = 0;
    let mut saw_digit = false;
    let mut saw_dot = false;
    let mut trunc = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'_' => {}
            b'.' => {
                if saw_dot {
                    return None;
                }
                saw_dot = true;
            }
            _ if c.is_ascii_hexdigit() => {
                saw_digit = true;
                let d = (c as char).to_digit(16)? as u64;
                if mant >> 60 == 0 {
                    mant = mant * 16 + d;
                    if saw_dot {
                        exp -= 4;
                    }
                } else {
                    trunc |= d != 0;
                    if !saw_dot {
                        exp += 4;
                    }
                }
            }
            _ => break,
        }
        i += 1;
    }
    if !saw_digit || i >= b.len() || lower(b[i]) != b'p' {
        return None;
    }
    let e: i64 = std::str::from_utf8(&b[i + 1..]).ok()?.parse().ok()?;
    if trunc {
        mant |= 1;
    }
    // mant * 2^(exp + e), rounded once by the float conversion of a value
    // with at most 64 significant bits.
    let total = exp.saturating_add(e);
    let mut v = mant as f64;
    let mut t = total;
    while t > 0 {
        let step = t.min(1000);
        v *= 2f64.powi(step as i32);
        t -= step;
    }
    while t < 0 {
        let step = (-t).min(1000);
        v /= 2f64.powi(step as i32);
        t += step;
    }
    Some(if neg { -v } else { v })
}

/// `strconv.ParseFloat(s, bitSize)`: Go's float syntax (decimal, hex with
/// a `p` exponent, underscores between digits, `inf`, `infinity`, `nan`);
/// a value too large is `±Inf` and `ErrRange`.
pub fn parse_float(s: &str, bit_size: i64) -> Result<f64, Error> {
    const FUNC: &str = "ParseFloat";
    if let Some((v, n)) = special(s.as_bytes()) {
        if n == s.len() {
            return Ok(v);
        }
        return Err(syntax_error(FUNC, s));
    }
    let b = s.as_bytes();
    let body = match b.first() {
        Some(b'+') | Some(b'-') => &s[1..],
        _ => s,
    };
    let hex = body.len() >= 2 && body.as_bytes()[0] == b'0' && lower(body.as_bytes()[1]) == b'x';
    if s.contains('_') && !underscore_ok(s) {
        return Err(syntax_error(FUNC, s));
    }
    let value = if hex {
        parse_hex_float(s)
    } else {
        let clean: String = s.chars().filter(|&c| c != '_').collect();
        // Go's decimal syntax is Rust's, less the special words handled
        // above (Rust would also take a signed "nan").
        if clean
            .bytes()
            .any(|c| c.is_ascii_alphabetic() && lower(c) != b'e')
        {
            None
        } else if bit_size == 32 {
            clean.parse::<f32>().ok().map(|v| v as f64)
        } else {
            clean.parse::<f64>().ok()
        }
    };
    let Some(v) = value else {
        return Err(syntax_error(FUNC, s));
    };
    let v = if bit_size == 32 { v as f32 as f64 } else { v };
    if v.is_infinite() {
        return Err(range_error(FUNC, s));
    }
    Ok(v)
}

/// Decimal digits of a float: `digits` (no leading or trailing zeros) is
/// the value `0.digits × 10^dp`; empty for zero.
struct Decimal {
    digits: Vec<u8>,
    dp: i64,
}

/// Parses Rust's `{:e}` output (`d.ddde-x`) of a finite non-negative
/// value.
fn decimal_from_exp(text: &str) -> Decimal {
    let (mant, exp) = text.split_once('e').unwrap_or((text, "0"));
    let exp: i64 = exp.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mant.bytes().filter(|c| c.is_ascii_digit()).collect();
    let lead = digits.iter().take_while(|&&c| c == b'0').count();
    if lead == digits.len() {
        return Decimal {
            digits: Vec::new(),
            dp: 0,
        };
    }
    digits.drain(..lead);
    while digits.last() == Some(&b'0') {
        digits.pop();
    }
    Decimal {
        digits,
        dp: exp + 1 - lead as i64,
    }
}

/// Parses Rust's `{:.N}` output of a finite non-negative value.
fn decimal_from_fixed(text: &str) -> Decimal {
    let (int, frac) = text.split_once('.').unwrap_or((text, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes()).collect();
    let lead = digits.iter().take_while(|&&c| c == b'0').count();
    if lead == digits.len() {
        return Decimal {
            digits: Vec::new(),
            dp: 0,
        };
    }
    digits.drain(..lead);
    while digits.last() == Some(&b'0') {
        digits.pop();
    }
    Decimal {
        digits,
        dp: int.len() as i64 - lead as i64,
    }
}

/// The shortest digits that read back as `v`. When two such forms are
/// equally near, Go takes the even last digit and Rust the larger one:
/// 992800745259014.25 ends in `.2`, not `.3` (issue #196).
fn shortest(v: f64, bit_size: u32) -> Decimal {
    let near = if bit_size == 32 {
        decimal_from_exp(&format!("{:e}", v as f32))
    } else {
        decimal_from_exp(&format!("{v:e}"))
    };
    let v = if bit_size == 32 { v as f32 as f64 } else { v };
    // A float with p binary places has exactly p decimals, the last one a
    // 5. So it lies halfway when p is one more than the decimals of `near`.
    let places = near.digits.len() as i64 - near.dp + 1;
    if (1..64).contains(&places) && (v * (1_u64 << places) as f64) % 2.0 == 1.0 {
        let mut even = significant(v, near.digits.len() + 1, 64);
        even.digits.pop();
        let digits = String::from_utf8_lossy(&even.digits);
        let written = format!("0.{digits}e{}", even.dp);
        // Below a power of two the smaller form can read back as another
        // number (2^-24).
        let reads_back = if bit_size == 32 {
            written.parse() == Ok(v as f32)
        } else {
            written.parse() == Ok(v)
        };
        if digits.ends_with(['0', '2', '4', '6', '8']) && reads_back {
            return even;
        }
    }
    near
}

/// `n` significant digits, correctly rounded.
fn significant(v: f64, n: usize, bit_size: u32) -> Decimal {
    let n = n.max(1);
    if bit_size == 32 {
        decimal_from_exp(&format!("{:.*e}", n - 1, v as f32))
    } else {
        decimal_from_exp(&format!("{:.*e}", n - 1, v))
    }
}

fn fmt_e(out: &mut String, d: &Decimal, prec: i64, fmt: u8) {
    out.push(if d.digits.is_empty() {
        '0'
    } else {
        d.digits[0] as char
    });
    if prec > 0 {
        out.push('.');
        let mut i = 1usize;
        let m = d.digits.len().min(prec as usize + 1);
        if i < m {
            out.push_str(std::str::from_utf8(&d.digits[i..m]).unwrap_or(""));
            i = m;
        }
        while i <= prec as usize {
            out.push('0');
            i += 1;
        }
    }
    out.push(fmt as char);
    let mut exp = d.dp - 1;
    if d.digits.is_empty() {
        exp = 0;
    }
    if exp < 0 {
        out.push('-');
        exp = -exp;
    } else {
        out.push('+');
    }
    if exp < 10 {
        out.push('0');
    }
    out.push_str(&exp.to_string());
}

fn fmt_f(out: &mut String, d: &Decimal, prec: i64) {
    let nd = d.digits.len() as i64;
    if d.dp > 0 {
        let m = nd.min(d.dp);
        out.push_str(std::str::from_utf8(&d.digits[..m as usize]).unwrap_or(""));
        for _ in m..d.dp {
            out.push('0');
        }
    } else {
        out.push('0');
    }
    if prec > 0 {
        out.push('.');
        for i in 1..=prec {
            let j = d.dp + i - 1;
            let ch = if 0 <= j && j < nd {
                d.digits[j as usize] as char
            } else {
                '0'
            };
            out.push(ch);
        }
    }
}

/// `strconv.FormatFloat(f, fmt, prec, bitSize)` for the formats `e E f g
/// G b`; precision -1 is the fewest digits that read back as `f`. The
/// hexadecimal formats `x X` are outside stage 4 (written `%x` as Go does
/// for an unknown format).
pub fn format_float(f: f64, fmt: u8, prec: i64, bit_size: u32) -> String {
    let bit_size = if bit_size == 32 { 32 } else { 64 };
    let f = if bit_size == 32 { f as f32 as f64 } else { f };
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 {
            "+Inf".into()
        } else {
            "-Inf".into()
        };
    }
    let neg = f.is_sign_negative();
    let a = f.abs();
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if fmt == b'b' {
        let (mant, exp) = if bit_size == 32 {
            let bits = (a as f32).to_bits();
            let e = ((bits >> 23) & 0xFF) as i64;
            let m = (bits & 0x7F_FFFF) as u64;
            if e == 0 {
                (m, -126 - 23)
            } else {
                (m | 1 << 23, e - 127 - 23)
            }
        } else {
            let bits = a.to_bits();
            let e = ((bits >> 52) & 0x7FF) as i64;
            let m = bits & 0xF_FFFF_FFFF_FFFF;
            if e == 0 {
                (m, -1022 - 52)
            } else {
                (m | 1 << 52, e - 1023 - 52)
            }
        };
        out.push_str(&mant.to_string());
        out.push('p');
        if exp >= 0 {
            out.push('+');
        }
        out.push_str(&exp.to_string());
        return out;
    }
    if !matches!(fmt, b'e' | b'E' | b'f' | b'F' | b'g' | b'G') {
        return format!("%{}", fmt as char);
    }
    let is_shortest = prec < 0;
    let mut prec = prec;
    let d = if is_shortest {
        let d = shortest(a, bit_size);
        let nd = d.digits.len() as i64;
        prec = match fmt {
            b'e' | b'E' => nd - 1,
            b'f' | b'F' => (nd - d.dp).max(0),
            _ => nd,
        };
        d
    } else {
        match fmt {
            b'e' | b'E' => significant(a, prec as usize + 1, bit_size),
            b'f' | b'F' => {
                if bit_size == 32 {
                    decimal_from_fixed(&format!("{:.*}", prec as usize, a as f32))
                } else {
                    decimal_from_fixed(&format!("{:.*}", prec as usize, a))
                }
            }
            _ => {
                if prec == 0 {
                    prec = 1;
                }
                significant(a, prec as usize, bit_size)
            }
        }
    };
    let nd = d.digits.len() as i64;
    match fmt {
        b'e' | b'E' => fmt_e(&mut out, &d, prec, fmt),
        b'f' | b'F' => fmt_f(&mut out, &d, prec),
        _ => {
            let mut eprec = prec;
            if eprec > nd && nd >= d.dp {
                eprec = nd;
            }
            if is_shortest {
                eprec = 6;
            }
            let exp = d.dp - 1;
            if exp < -4 || exp >= eprec {
                if prec > nd {
                    prec = nd;
                }
                fmt_e(&mut out, &d, prec - 1, fmt + b'e' - b'g');
            } else {
                if prec > d.dp {
                    prec = nd;
                }
                fmt_f(&mut out, &d, (prec - d.dp).max(0));
            }
        }
    }
    out
}

const LOWERHEX: &[u8] = b"0123456789abcdef";

fn append_escaped_rune(buf: &mut String, r: i32, quote: char, ascii_only: bool) {
    if r == quote as i32 || r == '\\' as i32 {
        buf.push('\\');
        buf.push(unicode::to_char(r));
        return;
    }
    if ascii_only {
        if r < 0x80 && unicode::is_print(r) {
            buf.push(r as u8 as char);
            return;
        }
    } else if unicode::is_print(r) {
        buf.push(unicode::to_char(r));
        return;
    }
    match r {
        0x07 => buf.push_str("\\a"),
        0x08 => buf.push_str("\\b"),
        0x0C => buf.push_str("\\f"),
        0x0A => buf.push_str("\\n"),
        0x0D => buf.push_str("\\r"),
        0x09 => buf.push_str("\\t"),
        0x0B => buf.push_str("\\v"),
        _ => {
            if r < ' ' as i32 || r == 0x7F {
                buf.push_str("\\x");
                buf.push(LOWERHEX[((r as u8) >> 4) as usize] as char);
                buf.push(LOWERHEX[((r as u8) & 0xF) as usize] as char);
            } else {
                let r = if super::utf8::valid_rune(r) {
                    r
                } else {
                    0xFFFD
                };
                if r < 0x10000 {
                    buf.push_str("\\u");
                    for s in (0..=12).rev().step_by(4) {
                        buf.push(LOWERHEX[((r >> s) & 0xF) as usize] as char);
                    }
                } else {
                    buf.push_str("\\U");
                    for s in (0..=28).rev().step_by(4) {
                        buf.push(LOWERHEX[((r >> s) & 0xF) as usize] as char);
                    }
                }
            }
        }
    }
}

fn quote_with(s: &str, quote: char, ascii_only: bool) -> String {
    let mut buf = String::with_capacity(s.len() + 2);
    buf.push(quote);
    for c in s.chars() {
        append_escaped_rune(&mut buf, c as i32, quote, ascii_only);
    }
    buf.push(quote);
    buf
}

/// `strconv.Quote(s)`: a double-quoted Go string literal; non-printable
/// runes escaped.
pub fn quote(s: &str) -> String {
    quote_with(s, '"', false)
}

/// `strconv.QuoteToASCII(s)`.
pub fn quote_to_ascii(s: &str) -> String {
    quote_with(s, '"', true)
}

/// `strconv.QuoteRune(r)`.
pub fn quote_rune(r: i32) -> String {
    let r = if super::utf8::valid_rune(r) {
        r
    } else {
        0xFFFD
    };
    let mut buf = String::from("'");
    append_escaped_rune(&mut buf, r, '\'', false);
    buf.push('\'');
    buf
}

/// `strconv.QuoteRuneToASCII(r)`.
pub fn quote_rune_to_ascii(r: i32) -> String {
    let r = if super::utf8::valid_rune(r) {
        r
    } else {
        0xFFFD
    };
    let mut buf = String::from("'");
    append_escaped_rune(&mut buf, r, '\'', true);
    buf.push('\'');
    buf
}

/// `strconv.CanBackquote(s)`: no control characters other than tab, no
/// backquote, no U+FEFF.
pub fn can_backquote(s: &str) -> bool {
    s.chars()
        .all(|c| c != '`' && c != '\u{FEFF}' && (c == '\t' || !(c < ' ' || c == '\u{7F}')))
}

/// `strconv.Unquote(s)`: the value of a Go string literal in double
/// quotes, backquotes or single quotes; `ErrSyntax` otherwise.
pub fn unquote(s: &str) -> Result<String, Error> {
    let bad = || err_syntax();
    let b = s.as_bytes();
    if b.len() < 2 {
        return Err(bad());
    }
    let q = b[0];
    if q != b[b.len() - 1] {
        return Err(bad());
    }
    let body = &s[1..s.len() - 1];
    match q {
        b'`' => {
            if body.contains('`') {
                return Err(bad());
            }
            Ok(body.replace('\r', ""))
        }
        // Go accepts `''` as the empty string.
        b'\'' if body.is_empty() => Ok(String::new()),
        b'"' | b'\'' => {
            let mut out = String::new();
            let mut chars = body.chars().peekable();
            let mut count = 0;
            while let Some(c) = chars.next() {
                count += 1;
                if c == q as char || c == '\n' {
                    return Err(bad());
                }
                if c != '\\' {
                    out.push(c);
                    continue;
                }
                let e = chars.next().ok_or_else(bad)?;
                let mut hex = |n: usize| -> Result<u32, Error> {
                    let mut v = 0u32;
                    for _ in 0..n {
                        let d = chars.next().and_then(|c| c.to_digit(16)).ok_or_else(bad)?;
                        v = v * 16 + d;
                    }
                    Ok(v)
                };
                match e {
                    'a' => out.push('\u{7}'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'v' => out.push('\u{b}'),
                    '\\' => out.push('\\'),
                    '\'' | '"' => {
                        if e as u8 != q {
                            return Err(bad());
                        }
                        out.push(e);
                    }
                    'x' => {
                        let v = hex(2)?;
                        if v >= 0x80 && q == b'"' {
                            // A byte that is not valid UTF-8 on its own.
                            return Err(bad());
                        }
                        out.push(char::from_u32(v).ok_or_else(bad)?);
                    }
                    'u' => out.push(char::from_u32(hex(4)?).ok_or_else(bad)?),
                    'U' => out.push(char::from_u32(hex(8)?).ok_or_else(bad)?),
                    '0'..='7' => {
                        let mut v = e.to_digit(8).unwrap_or(0);
                        for _ in 0..2 {
                            let d = chars.next().and_then(|c| c.to_digit(8)).ok_or_else(bad)?;
                            v = v * 8 + d;
                        }
                        if v > 255 || (v >= 0x80 && q == b'"') {
                            return Err(bad());
                        }
                        out.push(char::from_u32(v).ok_or_else(bad)?);
                    }
                    _ => return Err(bad()),
                }
            }
            if q == b'\'' && count == 0 {
                return Err(bad());
            }
            if q == b'\'' && out.chars().count() != 1 {
                return Err(bad());
            }
            Ok(out)
        }
        _ => Err(bad()),
    }
}
