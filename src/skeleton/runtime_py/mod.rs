//! Python behavior the converted program relies on, written by rustport
//! (the same files for every Python conversion; `docs/convert-python.md`).
//! Where Python and Rust differ, the converted code calls these instead of
//! writing its own: how numbers print (`str`, `repr`, format specs), how
//! they round and divide, how strings are measured and padded (code
//! points), how lists sort, what `print`, `sys.exit`, `open` and `pathlib`
//! do and the exact text of their errors, plus `json`, `csv` and
//! `argparse` (submodules). Where Python versions differ, this follows the
//! `python3` the samples were recorded with (3.14).

#![allow(dead_code)]
// Converted crates are edition 2021, which has no `if let ... &&` chains.
#![allow(clippy::collapsible_if)]

pub mod argparse;
pub mod csv;
pub mod folders;
pub mod json;
pub mod ospath;
pub mod pattern;
pub mod re;
pub mod time;

use std::cell::RefCell;
use std::cmp::Ordering;
use std::fmt;
use std::hash::Hash;
use std::io::{BufRead, Read, Write};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};

use indexmap::IndexMap;

// ---------------------------------------------------------------- errors

/// A Python exception of the standard library: its class (`ValueError`,
/// `FileNotFoundError`, `json.JSONDecodeError`, `csv.Error`,
/// `argparse.ArgumentTypeError`) and what `str(exc)` shows. `OSError` and
/// its subclasses also keep `errno`, `strerror` and `filename`.
#[derive(Debug, Clone, PartialEq)]
pub struct PyErr {
    pub class: String,
    pub message: String,
    pub errno: Option<i32>,
    pub strerror: Option<String>,
    pub filename: Option<String>,
}

/// The standard exception classes and the class each derives from.
const EXCEPTION_BASES: &[(&str, &str)] = &[
    ("SystemExit", "BaseException"),
    ("KeyboardInterrupt", "BaseException"),
    ("Exception", "BaseException"),
    ("ArithmeticError", "Exception"),
    ("ZeroDivisionError", "ArithmeticError"),
    ("OverflowError", "ArithmeticError"),
    ("AssertionError", "Exception"),
    ("AttributeError", "Exception"),
    ("EOFError", "Exception"),
    ("LookupError", "Exception"),
    ("IndexError", "LookupError"),
    ("KeyError", "LookupError"),
    ("NameError", "Exception"),
    ("OSError", "Exception"),
    ("FileExistsError", "OSError"),
    ("FileNotFoundError", "OSError"),
    ("IsADirectoryError", "OSError"),
    ("NotADirectoryError", "OSError"),
    ("PermissionError", "OSError"),
    ("RuntimeError", "Exception"),
    ("NotImplementedError", "RuntimeError"),
    ("RecursionError", "RuntimeError"),
    ("StopIteration", "Exception"),
    ("TypeError", "Exception"),
    ("ValueError", "Exception"),
    ("UnicodeError", "ValueError"),
    ("UnicodeDecodeError", "UnicodeError"),
    ("UnicodeEncodeError", "UnicodeError"),
    ("json.JSONDecodeError", "ValueError"),
    ("csv.Error", "Exception"),
    ("argparse.ArgumentError", "Exception"),
    ("argparse.ArgumentTypeError", "Exception"),
];

/// The class a standard exception class derives from.
pub fn exception_base(class: &str) -> Option<&'static str> {
    EXCEPTION_BASES
        .iter()
        .find(|(c, _)| *c == class)
        .map(|(_, base)| *base)
}

/// Whether `class` is `of` or derives from it (`FileNotFoundError` is an
/// `OSError`, `JSONDecodeError` a `ValueError`).
pub fn is_subclass(class: &str, of: &str) -> bool {
    // Other names of the same class (`IOError is OSError`).
    let canonical = |name| match name {
        "IOError" | "EnvironmentError" => "OSError",
        other => other,
    };
    let of = canonical(of);
    let mut current = Some(canonical(class));
    while let Some(c) = current {
        if c == of {
            return true;
        }
        current = exception_base(c);
    }
    false
}

impl PyErr {
    pub fn new(class: &str, message: impl Into<String>) -> PyErr {
        PyErr {
            class: class.to_string(),
            message: message.into(),
            errno: None,
            strerror: None,
            filename: None,
        }
    }

    pub fn value_error(message: impl Into<String>) -> PyErr {
        PyErr::new("ValueError", message)
    }

    pub fn type_error(message: impl Into<String>) -> PyErr {
        PyErr::new("TypeError", message)
    }

    /// `KeyError(key)`: `str()` shows the key's `repr`.
    pub fn key_error(key: &str) -> PyErr {
        PyErr::new("KeyError", repr_str(key))
    }

    pub fn index_error(message: impl Into<String>) -> PyErr {
        PyErr::new("IndexError", message)
    }

    /// `ZeroDivisionError: division by zero`.
    pub fn zero_division() -> PyErr {
        PyErr::new("ZeroDivisionError", "division by zero")
    }

    /// The `OSError` subclass Python raises for a failed system call on
    /// `filename`: `[Errno 2] No such file or directory: 'x.csv'`.
    pub fn os_error(err: &std::io::Error, filename: &str) -> PyErr {
        let errno = err.raw_os_error().unwrap_or(5);
        let class = match errno {
            2 => "FileNotFoundError",
            1 | 13 => "PermissionError",
            17 => "FileExistsError",
            20 => "NotADirectoryError",
            21 => "IsADirectoryError",
            _ => "OSError",
        };
        let strerror = strerror(errno);
        PyErr {
            class: class.to_string(),
            message: format!("[Errno {errno}] {strerror}: {}", repr_str(filename)),
            errno: Some(errno),
            strerror: Some(strerror),
            filename: Some(filename.to_string()),
        }
    }

    /// `isinstance(exc, class)`.
    pub fn is(&self, class: &str) -> bool {
        is_subclass(&self.class, class)
    }

    /// `exc.strerror`, or `None` printed as Python prints it.
    pub fn strerror_text(&self) -> String {
        self.strerror.clone().unwrap_or_else(|| "None".to_string())
    }
}

/// The C library's text for an error number (`No such file or
/// directory`), which Python shows too.
pub fn strerror(errno: i32) -> String {
    let text = std::io::Error::from_raw_os_error(errno).to_string();
    match text.rfind(" (os error ") {
        Some(at) => text[..at].to_string(),
        None => text,
    }
}

/// `str(exc)`.
impl fmt::Display for PyErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PyErr {}

// ---------------------------------------------------------------- numbers

/// A Python number that is sometimes an `int` and sometimes a `float`:
/// `str()` keeps them apart (`3` and `3.0`).
#[derive(Debug, Clone, Copy)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn as_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(x) => x,
        }
    }

    pub fn is_int(self) -> bool {
        matches!(self, Num::Int(_))
    }

    /// `a / b`: always a float.
    pub fn true_div(self, other: Num) -> Result<Num, PyErr> {
        true_div(self.as_f64(), other.as_f64()).map(Num::Float)
    }

    /// `a // b`.
    pub fn floor_div(self, other: Num) -> Result<Num, PyErr> {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => floor_div(a, b).map(Num::Int),
            (a, b) => floor_div_f64(a.as_f64(), b.as_f64()).map(Num::Float),
        }
    }

    /// `a % b`.
    pub fn modulo(self, other: Num) -> Result<Num, PyErr> {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => modulo(a, b).map(Num::Int),
            (a, b) => modulo_f64(a.as_f64(), b.as_f64()).map(Num::Float),
        }
    }
}

impl Default for Num {
    fn default() -> Num {
        Num::Int(0)
    }
}

impl From<i64> for Num {
    fn from(i: i64) -> Num {
        Num::Int(i)
    }
}

impl From<f64> for Num {
    fn from(x: f64) -> Num {
        Num::Float(x)
    }
}

/// Python's int never overflows; i64 does, which v1 leaves out of range:
/// the program stops with this message instead of wrapping or saturating.
const INT_OVERFLOW: &str = "integer overflow (Python int beyond 64 bits is outside rustport v1)";

fn int_op(a: i64, b: i64, op: fn(i64, i64) -> Option<i64>) -> i64 {
    op(a, b).expect(INT_OVERFLOW)
}

macro_rules! num_op {
    ($trait:ident, $method:ident, $checked:ident, $op:tt) => {
        impl std::ops::$trait for Num {
            type Output = Num;
            fn $method(self, other: Num) -> Num {
                match (self, other) {
                    (Num::Int(a), Num::Int(b)) => Num::Int(int_op(a, b, i64::$checked)),
                    (a, b) => Num::Float(a.as_f64() $op b.as_f64()),
                }
            }
        }
    };
}

num_op!(Add, add, checked_add, +);
num_op!(Sub, sub, checked_sub, -);
num_op!(Mul, mul, checked_mul, *);

impl std::ops::AddAssign for Num {
    fn add_assign(&mut self, other: Num) {
        *self = *self + other;
    }
}

impl std::ops::Neg for Num {
    type Output = Num;
    fn neg(self) -> Num {
        match self {
            Num::Int(a) => Num::Int(int_op(0, a, i64::checked_sub)),
            Num::Float(x) => Num::Float(-x),
        }
    }
}

impl PartialEq for Num {
    fn eq(&self, other: &Num) -> bool {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a == b,
            (a, b) => a.as_f64() == b.as_f64(),
        }
    }
}

impl PartialOrd for Num {
    fn partial_cmp(&self, other: &Num) -> Option<Ordering> {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a.partial_cmp(b),
            (a, b) => a.as_f64().partial_cmp(&b.as_f64()),
        }
    }
}

/// `str(n)`: `3` or `3.0`.
impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Num::Int(i) => write!(f, "{i}"),
            Num::Float(x) => f.write_str(&float_repr(*x)),
        }
    }
}

impl serde::Serialize for Num {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Num::Int(i) => s.serialize_i64(*i),
            Num::Float(x) => s.serialize_f64(*x),
        }
    }
}

/// `repr(x)` and `str(x)` of a float: the shortest digits that read back
/// as `x`, in fixed notation with `.0` when needed, or scientific notation
/// (`1e+16`, `1e-05`) when the exponent is below -4 or at least 16.
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let sign = if x < 0.0 { "-" } else { "" };
    let (digits, exp) = shortest_digits(x.abs());
    // `decpt`: the value is 0.<digits> * 10^decpt.
    let decpt = exp + 1;
    let body = if !(-4 < decpt && decpt <= 16) {
        let (first, rest) = digits.split_at(1);
        let e = decpt - 1;
        let mantissa = if rest.is_empty() {
            first.to_string()
        } else {
            format!("{first}.{rest}")
        };
        format!("{mantissa}e{}{:02}", if e < 0 { "-" } else { "+" }, e.abs())
    } else if decpt <= 0 {
        format!("0.{}{digits}", "0".repeat((-decpt) as usize))
    } else if decpt as usize >= digits.len() {
        format!("{digits}{}.0", "0".repeat(decpt as usize - digits.len()))
    } else {
        let (int, frac) = digits.split_at(decpt as usize);
        format!("{int}.{frac}")
    };
    format!("{sign}{body}")
}

/// The shortest digits that read back as a positive finite `x` and the
/// decimal exponent of the first one. When two such forms are equally near,
/// CPython takes the even last digit and Rust the larger one:
/// 992800745259014.25 ends in `.2`, not `.3` (issue #196).
fn shortest_digits(x: f64) -> (String, i32) {
    let parts = |scientific: String| {
        let (mantissa, exponent) = scientific
            .split_once('e')
            .expect("`{:e}` always writes an exponent");
        let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
        (digits, exponent.parse::<i32>().expect("a decimal exponent"))
    };
    let near = parts(format!("{x:e}"));
    // A double with p binary places has exactly p decimals, the last one a
    // 5. So it lies halfway when p is one more than the decimals of `near`.
    let places = near.0.len() as i32 - near.1;
    if (1..64).contains(&places) && (x * (1_u64 << places) as f64) % 2.0 == 1.0 {
        let (mut digits, exponent) = parts(format!("{x:.*e}", near.0.len()));
        digits.pop();
        // Below a power of two the smaller form can read back as another
        // number (2^-24).
        let written = format!("{digits}e{}", exponent + 1 - digits.len() as i32);
        if digits.ends_with(['0', '2', '4', '6', '8']) && written.parse() == Ok(x) {
            return (digits, exponent);
        }
    }
    near
}

/// `a / b` for floats.
pub fn true_div(a: f64, b: f64) -> Result<f64, PyErr> {
    if b == 0.0 {
        return Err(PyErr::zero_division());
    }
    Ok(a / b)
}

/// `a // b` for ints: rounds toward negative infinity.
pub fn floor_div(a: i64, b: i64) -> Result<i64, PyErr> {
    if b == 0 {
        return Err(PyErr::zero_division());
    }
    let q = int_op(a, b, i64::checked_div);
    Ok(if (a % b != 0) && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    })
}

/// `a % b` for ints: the result has the sign of `b`.
pub fn modulo(a: i64, b: i64) -> Result<i64, PyErr> {
    if b == 0 {
        return Err(PyErr::zero_division());
    }
    let r = a.checked_rem(b).unwrap_or(0);
    Ok(if r != 0 && ((r < 0) != (b < 0)) {
        r + b
    } else {
        r
    })
}

/// `a % b` for floats, as CPython computes it (`-0.0 % 5` is `0.0`,
/// `0.0 % -5` is `-0.0`).
pub fn modulo_f64(a: f64, b: f64) -> Result<f64, PyErr> {
    if b == 0.0 {
        return Err(PyErr::zero_division());
    }
    let mut m = a % b;
    if m != 0.0 {
        if (b < 0.0) != (m < 0.0) {
            m += b;
        }
    } else {
        m = 0.0_f64.copysign(b);
    }
    Ok(m)
}

/// `a // b` for floats, as CPython computes it.
pub fn floor_div_f64(a: f64, b: f64) -> Result<f64, PyErr> {
    if b == 0.0 {
        return Err(PyErr::zero_division());
    }
    let m = a % b;
    let mut div = (a - m) / b;
    if m != 0.0 && ((b < 0.0) != (m < 0.0)) {
        div -= 1.0;
    }
    if div != 0.0 {
        let floor = div.floor();
        if div - floor > 0.5 {
            div = floor + 1.0;
        } else {
            div = floor;
        }
    } else {
        div = 0.0_f64.copysign(a / b);
    }
    Ok(div)
}

/// `round(x, ndigits)` for a float and `ndigits >= 0`: correctly rounded,
/// halves to even on the exact binary value (`round(2.675, 2)` is `2.67`,
/// `round(0.125, 2)` is `0.12`).
pub fn round(x: f64, ndigits: u32) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let text = format!("{:.*}", ndigits as usize, x);
    let y: f64 = text.parse().expect("a formatted float reads back");
    // `round(-0.001, 2)` is `-0.0`.
    if y == 0.0 { 0.0_f64.copysign(x) } else { y }
}

/// The minor version of the Python 3 the original ran with. Only what
/// `sum` does with ints among floats depends on it.
static PYTHON_MINOR: AtomicU32 = AtomicU32::new(14);

/// Says the original ran with Python 3.`minor`. `main` calls it first when
/// the program adds floats with `sum` and `minor` is below 14.
pub fn set_python_minor(minor: u32) {
    PYTHON_MINOR.store(minor, AtomicOrdering::Relaxed);
}

/// `sum(items, start)`, with `start` 0 when the original gives none. ints
/// add up exactly until the first float; from there CPython keeps the part
/// each addition rounds away and adds it at the end (Neumaier's sum, since
/// 3.12), so `sum([0.1, 0.2, 0.3])` is `0.6` where `0.1 + 0.2 + 0.3` is
/// `0.6000000000000001`. No items give `start` itself: the int `0`.
pub fn sum<T: Into<Num>>(items: impl IntoIterator<Item = T>, start: impl Into<Num>) -> Num {
    // 3.12 and 3.13 add an int to a float sum without keeping that part.
    let keeps_ints = PYTHON_MINOR.load(AtomicOrdering::Relaxed) >= 14;
    let mut total = start.into();
    let mut low = 0.0;
    for item in items {
        let item = item.into();
        if let Num::Float(high) = total {
            let x = item.as_f64();
            let sum = high + x;
            if keeps_ints || !item.is_int() {
                low += if high.abs() >= x.abs() {
                    (high - sum) + x
                } else {
                    (x - sum) + high
                };
            }
            total = Num::Float(sum);
        } else {
            total += item;
        }
    }
    match total {
        // An infinite or NaN sum stays what it is.
        Num::Float(high) if low != 0.0 && low.is_finite() => Num::Float(high + low),
        _ => total,
    }
}

/// `round(x)` for a float: the nearest int, halves to even.
pub fn round_to_int(x: f64) -> Result<i64, PyErr> {
    if x.is_nan() {
        return Err(PyErr::value_error("cannot convert float NaN to integer"));
    }
    if x.is_infinite() {
        return Err(PyErr::new(
            "OverflowError",
            "cannot convert float infinity to integer",
        ));
    }
    let r = x.round_ties_even();
    // `as i64` would saturate: 2^63 itself is already out of range.
    let two_63 = -(i64::MIN as f64);
    if !(-two_63..two_63).contains(&r) {
        panic!("{INT_OVERFLOW}");
    }
    Ok(r as i64)
}

/// `round(n, ndigits)` for an int and `ndigits < 0`: halves to even
/// (`round(1250, -2)` is `1200`).
pub fn round_int(n: i64, ndigits: i32) -> i64 {
    if ndigits >= 0 {
        return n;
    }
    let Some(unit) = 10_i64.checked_pow((-ndigits) as u32) else {
        return 0;
    };
    let q = floor_div(n, unit).unwrap_or(0);
    let r = n - q * unit;
    let up = match (2 * r).cmp(&unit) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => q % 2 != 0,
    };
    (if up { q + 1 } else { q }) * unit
}

/// `int(s)`: surrounding whitespace, a sign, digits with single `_`
/// between them. `ValueError: invalid literal for int() with base 10: 'x'`.
pub fn int_parse(s: &str) -> Result<i64, PyErr> {
    let bad = || {
        PyErr::value_error(format!(
            "invalid literal for int() with base 10: {}",
            repr_str(s)
        ))
    };
    let t = strip(s, None);
    let (negative, body) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(&t)),
    };
    let digits = underscored_digits(body).ok_or_else(bad)?;
    let value: i64 = digits.parse().map_err(|_| bad())?;
    Ok(if negative { -value } else { value })
}

/// `body` without its underscores when it is digits with single `_`
/// between them; `None` otherwise.
fn underscored_digits(body: &str) -> Option<String> {
    if body.is_empty() || body.starts_with('_') || body.ends_with('_') || body.contains("__") {
        return None;
    }
    let digits: String = body.chars().filter(|c| *c != '_').collect();
    // Python also reads the decimal digits of other scripts; without
    // Unicode tables the runtime reads ASCII digits only.
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(digits)
}

/// `float(s)`: surrounding whitespace, `inf`/`infinity`/`nan` in any case,
/// decimal digits with single `_` between them, an exponent.
/// `ValueError: could not convert string to float: 'x'`.
pub fn float_parse(s: &str) -> Result<f64, PyErr> {
    let bad = || {
        PyErr::value_error(format!(
            "could not convert string to float: {}",
            repr_str(s)
        ))
    };
    let t = strip(s, None);
    let (sign, body) = match t.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, t.strip_prefix('+').unwrap_or(&t)),
    };
    let lower = body.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" {
        return Ok(sign * f64::INFINITY);
    }
    if lower == "nan" {
        return Ok(f64::NAN);
    }
    let (mantissa, exponent) = match lower.find('e') {
        Some(at) => (&lower[..at], Some(&lower[at + 1..])),
        None => (lower.as_str(), None),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (mantissa, None),
    };
    let part = |p: &str| -> Option<String> {
        if p.is_empty() {
            Some(String::new())
        } else {
            underscored_digits(p)
        }
    };
    let int = part(int).ok_or_else(bad)?;
    let frac = match frac {
        Some(f) => Some(part(f).ok_or_else(bad)?),
        None => None,
    };
    if int.is_empty() && frac.as_deref().is_none_or(str::is_empty) {
        return Err(bad());
    }
    let mut text = int;
    if let Some(f) = frac {
        text.push('.');
        text.push_str(&f);
    }
    if let Some(e) = exponent {
        let (e_sign, e_digits) = match e.strip_prefix('-') {
            Some(rest) => ("-", rest),
            None => ("", e.strip_prefix('+').unwrap_or(e)),
        };
        let e_digits = underscored_digits(e_digits).ok_or_else(bad)?;
        text.push('e');
        text.push_str(e_sign);
        text.push_str(&e_digits);
    }
    text.parse::<f64>().map(|v| sign * v).map_err(|_| bad())
}

// ---------------------------------------------------------------- str and repr

/// `str(x)`.
pub trait PyStr {
    fn py_str(&self) -> String;
}

/// `repr(x)`.
pub trait PyRepr {
    fn py_repr(&self) -> String;
}

/// `str(x)`.
pub fn str<T: PyStr + ?Sized>(x: &T) -> String {
    x.py_str()
}

/// `repr(x)`.
pub fn repr<T: PyRepr + ?Sized>(x: &T) -> String {
    x.py_repr()
}

macro_rules! int_str {
    ($($t:ty),*) => {$(
        impl PyStr for $t {
            fn py_str(&self) -> String {
                self.to_string()
            }
        }
        impl PyRepr for $t {
            fn py_repr(&self) -> String {
                self.to_string()
            }
        }
    )*};
}

int_str!(i64, i32, u32, u64, usize);

impl PyStr for f64 {
    fn py_str(&self) -> String {
        float_repr(*self)
    }
}

impl PyRepr for f64 {
    fn py_repr(&self) -> String {
        float_repr(*self)
    }
}

impl PyStr for bool {
    fn py_str(&self) -> String {
        if *self { "True" } else { "False" }.into()
    }
}

impl PyRepr for bool {
    fn py_repr(&self) -> String {
        self.py_str()
    }
}

impl PyStr for Num {
    fn py_str(&self) -> String {
        self.to_string()
    }
}

impl PyRepr for Num {
    fn py_repr(&self) -> String {
        self.to_string()
    }
}

impl PyStr for str {
    fn py_str(&self) -> String {
        self.to_string()
    }
}

impl PyRepr for str {
    fn py_repr(&self) -> String {
        repr_str(self)
    }
}

impl PyStr for String {
    fn py_str(&self) -> String {
        self.clone()
    }
}

impl PyRepr for String {
    fn py_repr(&self) -> String {
        repr_str(self)
    }
}

impl<T: PyStr + ?Sized> PyStr for &T {
    fn py_str(&self) -> String {
        (**self).py_str()
    }
}

impl<T: PyRepr + ?Sized> PyRepr for &T {
    fn py_repr(&self) -> String {
        (**self).py_repr()
    }
}

/// `None` prints as `None`.
impl<T: PyStr> PyStr for Option<T> {
    fn py_str(&self) -> String {
        match self {
            Some(v) => v.py_str(),
            None => "None".into(),
        }
    }
}

impl<T: PyRepr> PyRepr for Option<T> {
    fn py_repr(&self) -> String {
        match self {
            Some(v) => v.py_repr(),
            None => "None".into(),
        }
    }
}

/// Lists print their elements' `repr`.
impl<T: PyRepr> PyStr for Vec<T> {
    fn py_str(&self) -> String {
        self.py_repr()
    }
}

impl<T: PyRepr> PyRepr for Vec<T> {
    fn py_repr(&self) -> String {
        self.as_slice().py_repr()
    }
}

impl<T: PyRepr> PyStr for [T] {
    fn py_str(&self) -> String {
        self.py_repr()
    }
}

impl<T: PyRepr> PyRepr for [T] {
    fn py_repr(&self) -> String {
        let parts: Vec<String> = self.iter().map(PyRepr::py_repr).collect();
        format!("[{}]", parts.join(", "))
    }
}

impl<K: PyRepr, V: PyRepr> PyStr for IndexMap<K, V> {
    fn py_str(&self) -> String {
        self.py_repr()
    }
}

impl<K: PyRepr, V: PyRepr> PyRepr for IndexMap<K, V> {
    fn py_repr(&self) -> String {
        let parts: Vec<String> = self
            .iter()
            .map(|(k, v)| format!("{}: {}", k.py_repr(), v.py_repr()))
            .collect();
        format!("{{{}}}", parts.join(", "))
    }
}

macro_rules! tuple_str {
    ($($name:ident),+) => {
        impl<$($name: PyRepr),+> PyStr for ($($name,)+) {
            fn py_str(&self) -> String {
                self.py_repr()
            }
        }
        impl<$($name: PyRepr),+> PyRepr for ($($name,)+) {
            #[allow(non_snake_case)]
            fn py_repr(&self) -> String {
                let ($($name,)+) = self;
                let parts: Vec<String> = vec![$($name.py_repr()),+];
                if parts.len() == 1 {
                    format!("({},)", parts[0])
                } else {
                    format!("({})", parts.join(", "))
                }
            }
        }
    };
}

tuple_str!(A);
tuple_str!(A, B);
tuple_str!(A, B, C);
tuple_str!(A, B, C, D);

/// Whether `str.isprintable()` holds for `c`: not a control, format,
/// separator (other than the space), private-use or unassigned
/// character. Unassigned code points are known only in the ranges below
/// (the runtime has no Unicode tables).
pub fn is_printable(c: char) -> bool {
    let u = c as u32;
    if c == ' ' {
        return true;
    }
    if c.is_control() {
        return false;
    }
    let separator = matches!(
        u,
        0x00A0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000
    );
    let format = matches!(
        u,
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    );
    let private = matches!(u, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD);
    let unassigned =
        matches!(u, 0x0378..=0x0379 | 0x0380..=0x0383 | 0xFFFE..=0xFFFF) || (u & 0xFFFE) == 0xFFFE;
    !(separator || format || private || unassigned)
}

/// `repr(s)`: single quotes unless the text has `'` and no `"`; `\\`,
/// `\n`, `\r`, `\t` and the quote escaped; characters that are not
/// printable as `\xhh`, `\uhhhh` or `\Uhhhhhhhh`.
pub fn repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if is_printable(c) => out.push(c),
            c if (c as u32) < 0x100 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push(quote);
    out
}

// ---------------------------------------------------------------- format specs

/// A value `format(x, spec)` and f-strings (`f"{x:,.2f}"`) can format.
pub trait PyFormat {
    fn py_format(&self, spec: &str) -> Result<String, PyErr>;
}

/// `format(x, spec)`, `f"{x:spec}"`, `"{:spec}".format(x)`.
pub fn format<T: PyFormat + ?Sized>(x: &T, spec: &str) -> Result<String, PyErr> {
    x.py_format(spec)
}

/// A parsed format spec:
/// `[[fill]align][sign]["z"]["#"]["0"][width][grouping]["." precision][type]`.
#[derive(Debug, Clone, PartialEq)]
struct Spec {
    fill: char,
    align: Option<char>,
    /// The `0` flag: numbers without an alignment pad after the sign
    /// (`=`); with a fill given, `0` is just the start of the width.
    zero: bool,
    sign: char,
    z: bool,
    alternate: bool,
    width: usize,
    grouping: Option<char>,
    precision: Option<usize>,
    kind: Option<char>,
}

fn parse_spec(spec: &str) -> Result<Spec, PyErr> {
    let chars: Vec<char> = spec.chars().collect();
    let mut i = 0;
    let mut out = Spec {
        fill: ' ',
        align: None,
        zero: false,
        sign: '-',
        z: false,
        alternate: false,
        width: 0,
        grouping: None,
        precision: None,
        kind: None,
    };
    let is_align = |c: char| matches!(c, '<' | '>' | '^' | '=');
    let mut fill_given = false;
    if chars.len() >= 2 && is_align(chars[1]) {
        out.fill = chars[0];
        out.align = Some(chars[1]);
        fill_given = true;
        i = 2;
    } else if !chars.is_empty() && is_align(chars[0]) {
        out.align = Some(chars[0]);
        i = 1;
    }
    if i < chars.len() && matches!(chars[i], '+' | '-' | ' ') {
        out.sign = chars[i];
        i += 1;
    }
    if i < chars.len() && chars[i] == 'z' {
        out.z = true;
        i += 1;
    }
    if i < chars.len() && chars[i] == '#' {
        out.alternate = true;
        i += 1;
    }
    // CPython: `0` sets the fill unless one was given, and makes numbers
    // without an alignment pad after the sign (`format(-7, '05')` is
    // `-0007`, `format(7, '<05')` is `70000`, `format('ab', '05')` is
    // `ab000`).
    if !fill_given && i < chars.len() && chars[i] == '0' {
        out.fill = '0';
        out.zero = true;
        i += 1;
    }
    let start = i;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    if i > start {
        let text: String = chars[start..i].iter().collect();
        out.width = text
            .parse()
            .map_err(|_| PyErr::value_error("Too many decimal digits in format string"))?;
    }
    if i < chars.len() && matches!(chars[i], ',' | '_') {
        out.grouping = Some(chars[i]);
        i += 1;
    }
    if i < chars.len() && chars[i] == '.' {
        i += 1;
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return Err(PyErr::value_error("Format specifier missing precision"));
        }
        let text: String = chars[start..i].iter().collect();
        out.precision = Some(
            text.parse()
                .map_err(|_| PyErr::value_error("Too many decimal digits in format string"))?,
        );
    }
    if i < chars.len() {
        out.kind = Some(chars[i]);
        i += 1;
    }
    if i < chars.len() {
        return Err(PyErr::value_error("Invalid format specifier"));
    }
    Ok(out)
}

/// The alignment in effect: the given one, else `=` for a number with the
/// `0` flag, else the type's default (`>` for numbers, `<` for strings).
fn align_of(spec: &Spec, default_align: char) -> char {
    match spec.align {
        Some(a) => a,
        None if spec.zero && default_align == '>' => '=',
        None => default_align,
    }
}

/// Pads `body` (sign separate, for `=`) to the spec's width.
fn pad(spec: &Spec, sign: &str, body: &str, default_align: char) -> String {
    let len = sign.chars().count() + body.chars().count();
    if len >= spec.width {
        return format!("{sign}{body}");
    }
    let fill: String = std::iter::repeat_n(spec.fill, spec.width - len).collect();
    match align_of(spec, default_align) {
        '<' => format!("{sign}{body}{fill}"),
        '>' => format!("{fill}{sign}{body}"),
        '=' => format!("{sign}{fill}{body}"),
        _ => {
            let total = spec.width - len;
            let left = total / 2;
            let l: String = std::iter::repeat_n(spec.fill, left).collect();
            let r: String = std::iter::repeat_n(spec.fill, total - left).collect();
            format!("{l}{sign}{body}{r}")
        }
    }
}

/// Inserts the grouping character every `every` digits of the integer
/// part (`1234567.5` with `,` gives `1,234,567.5`).
fn group_digits(body: &str, sep: char, every: usize) -> String {
    let (int, rest) = match body.find(|c: char| !c.is_ascii_alphanumeric()) {
        Some(at) => (&body[..at], &body[at..]),
        None => (body, ""),
    };
    let digits: Vec<char> = int.chars().collect();
    let mut out = String::new();
    for (i, c) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(every) {
            out.push(sep);
        }
        out.push(*c);
    }
    out.push_str(rest);
    out
}

/// `0` padding with grouping puts separators into the padding too
/// (`format(1234, '010,')` is `00,001,234`). CPython's
/// `_PyUnicode_InsertThousandsGrouping`: groups from the right, each as
/// long as the width still left needs (at most `every`, at least 1), a
/// separator before the next one while width or digits remain; so the
/// result can pass the width by one (`format(1234.0, '010,.1f')` is
/// `0,001,234.0`).
fn zero_pad_grouped(spec: &Spec, sign: &str, body: &str, every: usize) -> Option<String> {
    let sep = spec.grouping?;
    if spec.fill != '0' || align_of(spec, '>') != '=' {
        return None;
    }
    let (int, rest) = match body.find(|c: char| !c.is_ascii_alphanumeric()) {
        Some(at) => (&body[..at], &body[at..]),
        None => (body, ""),
    };
    let digits: Vec<char> = int.chars().collect();
    let mut min_width =
        spec.width as isize - sign.chars().count() as isize - rest.chars().count() as isize;
    let mut remaining = digits.len();
    let mut groups: Vec<String> = Vec::new();
    loop {
        let wanted = (remaining as isize).max(min_width).max(1) as usize;
        let len = every.min(wanted);
        let taken = remaining.min(len);
        let mut group = "0".repeat(len - taken);
        group.extend(&digits[remaining - taken..remaining]);
        groups.push(group);
        remaining -= taken;
        min_width -= len as isize;
        if remaining == 0 && min_width <= 0 {
            break;
        }
        min_width -= 1;
    }
    groups.reverse();
    Some(format!("{sign}{}{rest}", groups.join(&sep.to_string())))
}

fn finish_number(spec: &Spec, negative: bool, body: String, every: usize) -> String {
    let sign = if negative {
        "-"
    } else {
        match spec.sign {
            '+' => "+",
            ' ' => " ",
            _ => "",
        }
    };
    if let Some(done) = zero_pad_grouped(spec, sign, &body, every) {
        return done;
    }
    let body = match spec.grouping {
        Some(sep) => group_digits(&body, sep, every),
        None => body,
    };
    pad(spec, sign, &body, '>')
}

fn unknown_code(kind: char, type_name: &str) -> PyErr {
    PyErr::value_error(format!(
        "Unknown format code '{kind}' for object of type '{type_name}'"
    ))
}

impl PyFormat for i64 {
    fn py_format(&self, spec: &str) -> Result<String, PyErr> {
        let s = parse_spec(spec)?;
        match s.kind {
            Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%') => (*self as f64).py_format(spec),
            None | Some('d' | 'n' | 'b' | 'o' | 'x' | 'X' | 'c') => {
                if s.precision.is_some() {
                    return Err(PyErr::value_error(
                        "Precision not allowed in integer format specifier",
                    ));
                }
                let n = self.unsigned_abs();
                let (body, every) = match s.kind {
                    Some('b') => (format!("{}{n:b}", if s.alternate { "0b" } else { "" }), 4),
                    Some('o') => (format!("{}{n:o}", if s.alternate { "0o" } else { "" }), 4),
                    Some('x') => (format!("{}{n:x}", if s.alternate { "0x" } else { "" }), 4),
                    Some('X') => (format!("{}{n:X}", if s.alternate { "0X" } else { "" }), 4),
                    Some('c') => {
                        let c = u32::try_from(*self)
                            .ok()
                            .and_then(char::from_u32)
                            .ok_or_else(|| {
                                PyErr::new("OverflowError", "%c arg not in range(0x110000)")
                            })?;
                        return Ok(pad(&s, "", &c.to_string(), '<'));
                    }
                    _ => (n.to_string(), 3),
                };
                if s.alternate && matches!(s.kind, Some('b' | 'o' | 'x' | 'X')) {
                    // The prefix goes before the padding with `=`.
                    let (prefix, digits) = body.split_at(2);
                    let sign = format!("{}{prefix}", if *self < 0 { "-" } else { "" });
                    let digits = match s.grouping {
                        Some(sep) => group_digits(digits, sep, every),
                        None => digits.to_string(),
                    };
                    return Ok(pad(&s, &sign, &digits, '>'));
                }
                Ok(finish_number(&s, *self < 0, body, every))
            }
            Some(k) => Err(unknown_code(k, "int")),
        }
    }
}

impl PyFormat for f64 {
    fn py_format(&self, spec: &str) -> Result<String, PyErr> {
        let s = parse_spec(spec)?;
        let x = *self;
        let upper = matches!(s.kind, Some('E' | 'F' | 'G'));
        let negative = x.is_sign_negative() && !x.is_nan();
        let a = x.abs();
        let body = if !a.is_finite() {
            let text = if a.is_nan() { "nan" } else { "inf" };
            let text = if upper {
                text.to_uppercase()
            } else {
                text.to_string()
            };
            let text = if s.kind == Some('%') {
                format!("{text}%")
            } else {
                text
            };
            // Infinity and NaN are padded like digits (`format(-inf,
            // '08.2f')` is `-0000inf`).
            let plain = s.clone();
            let sign = if negative {
                "-"
            } else {
                match s.sign {
                    '+' => "+",
                    ' ' => " ",
                    _ => "",
                }
            };
            return Ok(pad(&plain, sign, &text, '>'));
        } else {
            match s.kind {
                Some('f' | 'F') => fixed(a, s.precision.unwrap_or(6), s.alternate),
                Some('e' | 'E') => exponential(a, s.precision.unwrap_or(6), s.alternate, upper),
                Some('g' | 'G') => general(a, s.precision.unwrap_or(6), s.alternate, upper, false),
                Some('n') => general(a, s.precision.unwrap_or(6), s.alternate, false, false),
                Some('%') => format!(
                    "{}%",
                    fixed(a * 100.0, s.precision.unwrap_or(6), s.alternate)
                ),
                None => match s.precision {
                    None => {
                        let r = float_repr(a);
                        if s.alternate && !r.contains('.') && !r.contains('e') {
                            format!("{r}.")
                        } else {
                            r
                        }
                    }
                    Some(p) => general(a, p, s.alternate, false, true),
                },
                Some(k) => return Err(unknown_code(k, "float")),
            }
        };
        let rounded_zero = body.chars().all(|c| !c.is_ascii_digit() || c == '0');
        let negative = negative && !(s.z && rounded_zero);
        Ok(finish_number(&s, negative, body, 3))
    }
}

/// `f` notation of a non-negative finite value.
fn fixed(a: f64, precision: usize, alternate: bool) -> String {
    let text = format!("{a:.precision$}");
    if alternate && precision == 0 {
        format!("{text}.")
    } else {
        text
    }
}

/// `e` notation of a non-negative finite value: at least two exponent
/// digits.
fn exponential(a: f64, precision: usize, alternate: bool, upper: bool) -> String {
    let text = format!("{a:.precision$e}");
    let (mantissa, exp) = text.split_once('e').expect("an exponent");
    let exp: i32 = exp.parse().expect("a decimal exponent");
    let mantissa = if alternate && precision == 0 {
        format!("{mantissa}.")
    } else {
        mantissa.to_string()
    };
    let e = if upper { 'E' } else { 'e' };
    format!(
        "{mantissa}{e}{}{:02}",
        if exp < 0 { '-' } else { '+' },
        exp.abs()
    )
}

/// `g` notation (and the empty type with a precision, `repr_like`: fixed
/// notation keeps one digit after the point).
fn general(a: f64, precision: usize, alternate: bool, upper: bool, repr_like: bool) -> String {
    let p = precision.max(1);
    if a == 0.0 {
        return if alternate {
            format!("0.{}", "0".repeat(p - 1))
        } else if repr_like {
            "0.0".into()
        } else {
            "0".into()
        };
    }
    // The exponent after rounding to p significant digits.
    let sci = format!("{a:.*e}", p - 1);
    let exp: i32 = sci
        .split_once('e')
        .expect("an exponent")
        .1
        .parse()
        .expect("a decimal exponent");
    // CPython: `g` switches to the exponent at exp >= p, the empty type
    // (repr_like) one digit earlier, at exp >= p - 1.
    let limit = if repr_like { p as i32 - 1 } else { p as i32 };
    let use_fixed = -4 <= exp && exp < limit;
    let mut text = if use_fixed {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        format!("{a:.decimals$}")
    } else {
        exponential(a, p - 1, false, upper)
    };
    if !alternate {
        let (mantissa, exp_part) = match text.find(['e', 'E']) {
            Some(at) => (text[..at].to_string(), text[at..].to_string()),
            None => (text.clone(), String::new()),
        };
        let mut mantissa = mantissa;
        if mantissa.contains('.') {
            while mantissa.ends_with('0') {
                mantissa.pop();
            }
            if mantissa.ends_with('.') {
                if repr_like && use_fixed {
                    mantissa.push('0');
                } else {
                    mantissa.pop();
                }
            }
        } else if repr_like && use_fixed {
            mantissa.push_str(".0");
        }
        text = format!("{mantissa}{exp_part}");
    } else if !text.contains('.') {
        match text.find(['e', 'E']) {
            Some(at) => text.insert(at, '.'),
            None => text.push('.'),
        }
    }
    text
}

impl PyFormat for Num {
    fn py_format(&self, spec: &str) -> Result<String, PyErr> {
        match self {
            Num::Int(i) => i.py_format(spec),
            Num::Float(x) => x.py_format(spec),
        }
    }
}

impl PyFormat for bool {
    fn py_format(&self, spec: &str) -> Result<String, PyErr> {
        if spec.is_empty() {
            return Ok(self.py_str());
        }
        i64::from(*self).py_format(spec)
    }
}

impl PyFormat for str {
    fn py_format(&self, spec: &str) -> Result<String, PyErr> {
        let s = parse_spec(spec)?;
        match s.kind {
            None | Some('s') => {}
            Some(k) => return Err(unknown_code(k, "str")),
        }
        if s.sign != '-' {
            return Err(PyErr::value_error(
                "Sign not allowed in string format specifier",
            ));
        }
        if s.alternate {
            return Err(PyErr::value_error(
                "Alternate form (#) not allowed in string format specifier",
            ));
        }
        if s.align == Some('=') {
            return Err(PyErr::value_error(
                "'=' alignment not allowed in string format specifier",
            ));
        }
        if s.grouping.is_some() {
            return Err(PyErr::value_error(format!(
                "Cannot specify '{}' with 's'.",
                s.grouping.unwrap_or(',')
            )));
        }
        let text: String = match s.precision {
            Some(p) => self.chars().take(p).collect(),
            None => self.to_string(),
        };
        Ok(pad(&s, "", &text, '<'))
    }
}

impl PyFormat for String {
    fn py_format(&self, spec: &str) -> Result<String, PyErr> {
        self.as_str().py_format(spec)
    }
}

impl<T: PyFormat + ?Sized> PyFormat for &T {
    fn py_format(&self, spec: &str) -> Result<String, PyErr> {
        (**self).py_format(spec)
    }
}

/// A value `old % (values)` formats: `%s`, `%r`, `%d`, `%i`, `%f`, `%e`,
/// `%g`, `%x`, `%o`, `%c`, `%%` with flags `-+ 0#`, width and precision.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Str(String),
    Int(i64),
    Float(f64),
}

impl From<&str> for Arg {
    fn from(s: &str) -> Arg {
        Arg::Str(s.to_string())
    }
}

impl From<String> for Arg {
    fn from(s: String) -> Arg {
        Arg::Str(s)
    }
}

impl From<i64> for Arg {
    fn from(i: i64) -> Arg {
        Arg::Int(i)
    }
}

impl From<f64> for Arg {
    fn from(x: f64) -> Arg {
        Arg::Float(x)
    }
}

impl From<Num> for Arg {
    fn from(n: Num) -> Arg {
        match n {
            Num::Int(i) => Arg::Int(i),
            Num::Float(x) => Arg::Float(x),
        }
    }
}

/// `template % args` (printf-style formatting).
pub fn percent(template: &str, args: &[Arg]) -> Result<String, PyErr> {
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::new();
    let mut next = 0;
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '%' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        i += 1;
        let mut flags = String::new();
        while i < chars.len() && matches!(chars[i], '-' | '+' | ' ' | '0' | '#') {
            flags.push(chars[i]);
            i += 1;
        }
        let mut width = String::new();
        while i < chars.len() && chars[i].is_ascii_digit() {
            width.push(chars[i]);
            i += 1;
        }
        let mut precision = None;
        if i < chars.len() && chars[i] == '.' {
            i += 1;
            let mut p = String::new();
            while i < chars.len() && chars[i].is_ascii_digit() {
                p.push(chars[i]);
                i += 1;
            }
            precision = Some(p.parse::<usize>().unwrap_or(0));
        }
        let Some(&conv) = chars.get(i) else {
            return Err(PyErr::value_error("incomplete format"));
        };
        i += 1;
        if conv == '%' {
            out.push('%');
            continue;
        }
        let Some(arg) = args.get(next) else {
            return Err(PyErr::type_error("not enough arguments for format string"));
        };
        next += 1;
        let align = if flags.contains('-') { "<" } else { ">" };
        let sign = if flags.contains('+') {
            "+"
        } else if flags.contains(' ') {
            " "
        } else {
            ""
        };
        let zero = if flags.contains('0') && !flags.contains('-') {
            "0"
        } else {
            ""
        };
        let alt = if flags.contains('#') { "#" } else { "" };
        // `%05d` pads after the sign (`-0007`); strings ignore the `0`.
        let num_align = if zero.is_empty() { align } else { "" };
        let prec = precision.map(|p| format!(".{p}")).unwrap_or_default();
        let piece = match (conv, arg) {
            ('s', a) => {
                let text = match a {
                    Arg::Str(s) => s.clone(),
                    Arg::Int(n) => n.to_string(),
                    Arg::Float(x) => float_repr(*x),
                };
                text.as_str().py_format(&format!("{align}{width}{prec}"))?
            }
            ('r', a) => {
                let text = match a {
                    Arg::Str(s) => repr_str(s),
                    Arg::Int(n) => n.to_string(),
                    Arg::Float(x) => float_repr(*x),
                };
                text.as_str().py_format(&format!("{align}{width}{prec}"))?
            }
            ('d' | 'i' | 'u', a) => {
                let n = match a {
                    Arg::Int(n) => *n,
                    Arg::Float(x) => x.trunc() as i64,
                    Arg::Str(_) => {
                        return Err(PyErr::type_error(format!(
                            "%{conv} format: a real number is required, not str"
                        )));
                    }
                };
                n.py_format(&format!("{num_align}{sign}{zero}{width}"))?
            }
            ('x' | 'X' | 'o', Arg::Int(n)) => {
                n.py_format(&format!("{num_align}{sign}{alt}{zero}{width}{conv}"))?
            }
            ('f' | 'F' | 'e' | 'E' | 'g' | 'G', a) => {
                let x = match a {
                    Arg::Int(n) => *n as f64,
                    Arg::Float(x) => *x,
                    Arg::Str(_) => {
                        return Err(PyErr::type_error(
                            "must be real number, not str".to_string(),
                        ));
                    }
                };
                let prec = if prec.is_empty() {
                    ".6".to_string()
                } else {
                    prec.clone()
                };
                x.py_format(&format!("{num_align}{sign}{alt}{zero}{width}{prec}{conv}"))?
            }
            ('c', Arg::Int(n)) => n.py_format(&format!("{align}{width}c"))?,
            ('c', Arg::Str(s)) if s.chars().count() == 1 => {
                s.as_str().py_format(&format!("{align}{width}"))?
            }
            (c, _) => {
                return Err(PyErr::value_error(format!(
                    "unsupported format character '{c}' (0x{:x}) at index {}",
                    c as u32,
                    i - 1
                )));
            }
        };
        out.push_str(&piece);
    }
    if next < args.len() {
        return Err(PyErr::type_error(
            "not all arguments converted during string formatting",
        ));
    }
    Ok(out)
}

// ---------------------------------------------------------------- strings

/// `len(s)`: code points.
pub fn len(s: &str) -> usize {
    s.chars().count()
}

/// Python's index rules for a sequence of `n`: negative counts from the
/// end, out-of-range clamps (for slices).
fn clamp(i: Option<i64>, n: usize, default: usize) -> usize {
    match i {
        None => default,
        Some(i) if i < 0 => (n as i64 + i).max(0) as usize,
        Some(i) => (i as usize).min(n),
    }
}

/// `s[start:stop]` by code points.
pub fn slice(s: &str, start: Option<i64>, stop: Option<i64>) -> String {
    let n = len(s);
    let a = clamp(start, n, 0);
    let b = clamp(stop, n, n);
    if a >= b {
        return String::new();
    }
    s.chars().skip(a).take(b - a).collect()
}

/// `items[start:stop]` for a list.
pub fn slice_list<T: Clone>(items: &[T], start: Option<i64>, stop: Option<i64>) -> Vec<T> {
    let n = items.len();
    let a = clamp(start, n, 0);
    let b = clamp(stop, n, n);
    if a >= b {
        return Vec::new();
    }
    items[a..b].to_vec()
}

/// `s[i]` by code point; `IndexError: string index out of range`.
pub fn char_at(s: &str, i: i64) -> Result<String, PyErr> {
    let n = len(s) as i64;
    let at = if i < 0 { n + i } else { i };
    if at < 0 || at >= n {
        return Err(PyErr::index_error("string index out of range"));
    }
    Ok(s.chars()
        .nth(at as usize)
        .map(String::from)
        .unwrap_or_default())
}

/// `items[i]`; `IndexError: list index out of range`.
pub fn index<T>(items: &[T], i: i64) -> Result<&T, PyErr> {
    let n = items.len() as i64;
    let at = if i < 0 { n + i } else { i };
    if at < 0 || at >= n {
        return Err(PyErr::index_error("list index out of range"));
    }
    Ok(&items[at as usize])
}

fn fill_of(width: usize, s: &str) -> usize {
    width.saturating_sub(len(s))
}

/// `s.ljust(width, fill)`.
pub fn ljust(s: &str, width: usize, fill: char) -> String {
    let n = fill_of(width, s);
    format!("{s}{}", std::iter::repeat_n(fill, n).collect::<String>())
}

/// `s.rjust(width, fill)`.
pub fn rjust(s: &str, width: usize, fill: char) -> String {
    let n = fill_of(width, s);
    format!("{}{s}", std::iter::repeat_n(fill, n).collect::<String>())
}

/// `s.center(width, fill)`: the extra fill goes left when the width is
/// odd and the padding is odd, as CPython does it.
pub fn center(s: &str, width: usize, fill: char) -> String {
    let marg = fill_of(width, s);
    if marg == 0 {
        return s.to_string();
    }
    let left = marg / 2 + (marg & width & 1);
    let right = marg - left;
    format!(
        "{}{s}{}",
        std::iter::repeat_n(fill, left).collect::<String>(),
        std::iter::repeat_n(fill, right).collect::<String>()
    )
}

/// `s.zfill(width)`.
pub fn zfill(s: &str, width: usize) -> String {
    let n = fill_of(width, s);
    if n == 0 {
        return s.to_string();
    }
    let zeros = "0".repeat(n);
    match s.chars().next() {
        Some(c @ ('+' | '-')) => format!("{c}{zeros}{}", &s[1..]),
        _ => format!("{zeros}{s}"),
    }
}

/// `str.isspace()` for one character: Unicode whitespace plus the
/// separators `\x1c`-`\x1f`.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c as u32, 0x1C..=0x1F | 0x85)
}

/// `s.strip()` (Python whitespace) or `s.strip(chars)`.
pub fn strip(s: &str, chars: Option<&str>) -> String {
    match chars {
        None => s.trim_matches(is_space).to_string(),
        Some(set) => s.trim_matches(|c| set.contains(c)).to_string(),
    }
}

/// `s.lstrip()` / `s.lstrip(chars)`.
pub fn lstrip(s: &str, chars: Option<&str>) -> String {
    match chars {
        None => s.trim_start_matches(is_space).to_string(),
        Some(set) => s.trim_start_matches(|c| set.contains(c)).to_string(),
    }
}

/// `s.rstrip()` / `s.rstrip(chars)`.
pub fn rstrip(s: &str, chars: Option<&str>) -> String {
    match chars {
        None => s.trim_end_matches(is_space).to_string(),
        Some(set) => s.trim_end_matches(|c| set.contains(c)).to_string(),
    }
}

/// `s.split()` / `s.split(sep)` with `maxsplit` (`-1`: no limit).
/// `ValueError: empty separator`.
pub fn split(s: &str, sep: Option<&str>, maxsplit: i64) -> Result<Vec<String>, PyErr> {
    match sep {
        Some("") => Err(PyErr::value_error("empty separator")),
        Some(sep) => {
            let mut out = Vec::new();
            let mut rest = s;
            while maxsplit < 0 || (out.len() as i64) < maxsplit {
                match rest.find(sep) {
                    Some(at) => {
                        out.push(rest[..at].to_string());
                        rest = &rest[at + sep.len()..];
                    }
                    None => break,
                }
            }
            out.push(rest.to_string());
            Ok(out)
        }
        None => {
            let mut out = Vec::new();
            let mut rest = s.trim_start_matches(is_space);
            while !rest.is_empty() {
                if maxsplit >= 0 && out.len() as i64 >= maxsplit {
                    out.push(rest.to_string());
                    break;
                }
                let end = rest.find(is_space).unwrap_or(rest.len());
                out.push(rest[..end].to_string());
                rest = rest[end..].trim_start_matches(is_space);
            }
            Ok(out)
        }
    }
}

/// `s.splitlines()` (`keepends`: keep the line breaks). Breaks are the
/// ones Python knows: `\n`, `\r`, `\r\n`, `\x0b`, `\x0c`, `\x1c`-`\x1e`,
/// `\x85`, `\u2028`, `\u2029`.
pub fn splitlines(s: &str, keepends: bool) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut line = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let is_break = matches!(
            c,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if is_break {
            let mut end = c.to_string();
            if c == '\r' && chars.get(i + 1) == Some(&'\n') {
                end.push('\n');
                i += 1;
            }
            if keepends {
                line.push_str(&end);
            }
            out.push(std::mem::take(&mut line));
        } else {
            line.push(c);
        }
        i += 1;
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

// ---------------------------------------------------------------- order

/// Python's `<` for the values `sorted`, `min`, `max` compare.
pub trait PyOrd {
    fn py_cmp(&self, other: &Self) -> Ordering;
}

macro_rules! ord_total {
    ($($t:ty),*) => {$(
        impl PyOrd for $t {
            fn py_cmp(&self, other: &Self) -> Ordering {
                self.cmp(other)
            }
        }
    )*};
}

ord_total!(i64, i32, u32, u64, usize, bool, String, str);

/// Floats compare by value; NaN compares equal to everything (Python's
/// sort leaves such orders unspecified).
impl PyOrd for f64 {
    fn py_cmp(&self, other: &Self) -> Ordering {
        self.partial_cmp(other).unwrap_or(Ordering::Equal)
    }
}

impl PyOrd for Num {
    fn py_cmp(&self, other: &Self) -> Ordering {
        self.partial_cmp(other).unwrap_or(Ordering::Equal)
    }
}

impl<T: PyOrd + ?Sized> PyOrd for &T {
    fn py_cmp(&self, other: &Self) -> Ordering {
        (**self).py_cmp(*other)
    }
}

impl<T: PyOrd> PyOrd for Vec<T> {
    fn py_cmp(&self, other: &Self) -> Ordering {
        for (a, b) in self.iter().zip(other) {
            match a.py_cmp(b) {
                Ordering::Equal => {}
                found => return found,
            }
        }
        self.len().cmp(&other.len())
    }
}

/// `None` sorts first here; Python refuses to compare it (TypeError).
impl<T: PyOrd> PyOrd for Option<T> {
    fn py_cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Some(a), Some(b)) => a.py_cmp(b),
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
        }
    }
}

macro_rules! tuple_ord {
    ($($name:ident $idx:tt),+) => {
        impl<$($name: PyOrd),+> PyOrd for ($($name,)+) {
            fn py_cmp(&self, other: &Self) -> Ordering {
                $(
                    match self.$idx.py_cmp(&other.$idx) {
                        Ordering::Equal => {}
                        found => return found,
                    }
                )+
                Ordering::Equal
            }
        }
    };
}

tuple_ord!(A 0);
tuple_ord!(A 0, B 1);
tuple_ord!(A 0, B 1, C 2);
tuple_ord!(A 0, B 1, C 2, D 3);

/// `items.sort(key=key, reverse=reverse)`: stable, and with `reverse`
/// equal items keep their order (as in Python).
pub fn sort_by_key<T, K: PyOrd>(items: &mut [T], mut key: impl FnMut(&T) -> K, reverse: bool) {
    let mut keyed: Vec<(K, usize)> = items.iter().enumerate().map(|(i, t)| (key(t), i)).collect();
    keyed.sort_by(|a, b| {
        let order = a.0.py_cmp(&b.0);
        if reverse { order.reverse() } else { order }
    });
    let order: Vec<usize> = keyed.into_iter().map(|(_, i)| i).collect();
    apply_order(items, &order);
}

/// `items.sort(reverse=reverse)`.
pub fn sort<T: PyOrd>(items: &mut [T], reverse: bool) {
    items.sort_by(|a, b| {
        let order = a.py_cmp(b);
        if reverse { order.reverse() } else { order }
    });
}

/// `sorted(items, key=key, reverse=reverse)`.
pub fn sorted_by_key<T: Clone, K: PyOrd>(
    items: &[T],
    key: impl FnMut(&T) -> K,
    reverse: bool,
) -> Vec<T> {
    let mut out = items.to_vec();
    sort_by_key(&mut out, key, reverse);
    out
}

/// `sorted(items, reverse=reverse)`.
pub fn sorted<T: Clone + PyOrd>(items: &[T], reverse: bool) -> Vec<T> {
    let mut out = items.to_vec();
    sort(&mut out, reverse);
    out
}

/// Puts `items` in the order of the original indexes in `order`.
fn apply_order<T>(items: &mut [T], order: &[usize]) {
    let mut place: Vec<usize> = vec![0; order.len()];
    for (to, from) in order.iter().enumerate() {
        place[*from] = to;
    }
    for i in 0..items.len() {
        while place[i] != i {
            let j = place[i];
            items.swap(i, j);
            place.swap(i, j);
        }
    }
}

/// `min(items, key=key)`: the first of the smallest; `None` when empty
/// (Python: `ValueError`).
pub fn min_by_key<T, K: PyOrd>(items: &[T], mut key: impl FnMut(&T) -> K) -> Option<&T> {
    let mut best: Option<(&T, K)> = None;
    for item in items {
        let k = key(item);
        match &best {
            Some((_, bk)) if k.py_cmp(bk) != Ordering::Less => {}
            _ => best = Some((item, k)),
        }
    }
    best.map(|(item, _)| item)
}

/// `max(items, key=key)`: the first of the largest.
pub fn max_by_key<T, K: PyOrd>(items: &[T], mut key: impl FnMut(&T) -> K) -> Option<&T> {
    let mut best: Option<(&T, K)> = None;
    for item in items {
        let k = key(item);
        match &best {
            Some((_, bk)) if k.py_cmp(bk) != Ordering::Greater => {}
            _ => best = Some((item, k)),
        }
    }
    best.map(|(item, _)| item)
}

// ---------------------------------------------------------------- collections

/// The zero a counter starts from.
pub trait Zero: Copy + std::ops::Add<Output = Self> + PyOrd {
    fn zero() -> Self;
    /// `self + other`, stopping on an int overflow (never wrapping).
    fn plus(self, other: Self) -> Self {
        self + other
    }
}

impl Zero for i64 {
    fn zero() -> i64 {
        0
    }
    fn plus(self, other: i64) -> i64 {
        int_op(self, other, i64::checked_add)
    }
}

impl Zero for f64 {
    fn zero() -> f64 {
        0.0
    }
}

impl Zero for Num {
    fn zero() -> Num {
        Num::Int(0)
    }
}

/// `collections.Counter`: counts by key in insertion order; a missing key
/// counts 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Counter<K: Hash + Eq, V = i64> {
    pub map: IndexMap<K, V>,
}

impl<K: Hash + Eq, V> Default for Counter<K, V> {
    fn default() -> Self {
        Counter {
            map: IndexMap::new(),
        }
    }
}

impl<K: Hash + Eq + Clone> Counter<K, i64> {
    /// `Counter(iterable)`: one count per item.
    pub fn from_items(items: impl IntoIterator<Item = K>) -> Counter<K, i64> {
        let mut c: Counter<K, i64> = Counter::default();
        for item in items {
            c.add(item, 1);
        }
        c
    }
}

impl<K: Hash + Eq + Clone, V: Zero> Counter<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    /// `c[key]`.
    pub fn get(&self, key: &K) -> V {
        self.map.get(key).copied().unwrap_or_else(V::zero)
    }

    /// `c[key] += n`.
    pub fn add(&mut self, key: K, n: V) {
        let entry = self.map.entry(key).or_insert_with(V::zero);
        *entry = entry.plus(n);
    }

    /// `c.most_common(n)`: by count, largest first; equal counts in
    /// insertion order.
    pub fn most_common(&self, n: Option<usize>) -> Vec<(K, V)> {
        let mut items: Vec<(K, V)> = self.map.iter().map(|(k, v)| (k.clone(), *v)).collect();
        sort_by_key(&mut items, |(_, v)| *v, true);
        if let Some(n) = n {
            items.truncate(n);
        }
        items
    }

    /// `c.total()`.
    pub fn total(&self) -> V {
        self.map.values().fold(V::zero(), |a, b| a.plus(*b))
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl<K: Hash + Eq + serde::Serialize, V: serde::Serialize> serde::Serialize for Counter<K, V> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.map.serialize(s)
    }
}

/// `collections.defaultdict`: a missing key gets the factory's value when
/// it is first used.
pub struct DefaultDict<K: Hash + Eq, V> {
    pub map: IndexMap<K, V>,
    factory: Rc<dyn Fn() -> V>,
}

impl<K: Hash + Eq, V> DefaultDict<K, V> {
    pub fn new(factory: impl Fn() -> V + 'static) -> Self {
        DefaultDict {
            map: IndexMap::new(),
            factory: Rc::new(factory),
        }
    }

    /// `d[key]` for changing it: inserts the factory's value first.
    pub fn entry(&mut self, key: K) -> &mut V {
        let factory = Rc::clone(&self.factory);
        self.map.entry(key).or_insert_with(|| factory())
    }

    /// `dict(d)`.
    pub fn into_map(self) -> IndexMap<K, V> {
        self.map
    }
}

impl<K: Hash + Eq + Clone, V: Clone> Clone for DefaultDict<K, V> {
    fn clone(&self) -> Self {
        DefaultDict {
            map: self.map.clone(),
            factory: Rc::clone(&self.factory),
        }
    }
}

impl<K: Hash + Eq + fmt::Debug, V: fmt::Debug> fmt::Debug for DefaultDict<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DefaultDict").field(&self.map).finish()
    }
}

impl<K: Hash + Eq, V: PartialEq> PartialEq for DefaultDict<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.map == other.map
    }
}

/// `range(start, stop, step)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: i64,
    pub stop: i64,
    pub step: i64,
}

impl Range {
    pub fn new(start: i64, stop: i64) -> Range {
        Range {
            start,
            stop,
            step: 1,
        }
    }

    /// `x in r`.
    pub fn contains(&self, x: i64) -> bool {
        if self.step > 0 {
            x >= self.start && x < self.stop && (x - self.start) % self.step == 0
        } else {
            x <= self.start && x > self.stop && (self.start - x) % (-self.step) == 0
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = i64> {
        let Range { start, stop, step } = *self;
        let mut at = start;
        std::iter::from_fn(move || {
            let more = if step > 0 { at < stop } else { at > stop };
            if !more || step == 0 {
                return None;
            }
            let v = at;
            at += step;
            Some(v)
        })
    }

    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A Python value of the kinds JSON has, for the places a program mixes
/// them (`{"count": 3, "average": 1.5, "top": None}`).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Dict(IndexMap<String, Value>),
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(i: i64) -> Value {
        Value::Int(i)
    }
}

impl From<f64> for Value {
    fn from(x: f64) -> Value {
        Value::Float(x)
    }
}

impl From<Num> for Value {
    fn from(n: Num) -> Value {
        match n {
            Num::Int(i) => Value::Int(i),
            Num::Float(x) => Value::Float(x),
        }
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.to_string())
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Value {
        v.map_or(Value::None, Into::into)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(v: Vec<T>) -> Value {
        Value::List(v.into_iter().map(Into::into).collect())
    }
}

impl<T: Into<Value>> From<IndexMap<String, T>> for Value {
    fn from(m: IndexMap<String, T>) -> Value {
        Value::Dict(m.into_iter().map(|(k, v)| (k, v.into())).collect())
    }
}

impl PyRepr for Value {
    fn py_repr(&self) -> String {
        match self {
            Value::None => "None".into(),
            Value::Bool(b) => b.py_repr(),
            Value::Int(i) => i.to_string(),
            Value::Float(x) => float_repr(*x),
            Value::Str(s) => repr_str(s),
            Value::List(items) => items.py_repr(),
            Value::Dict(map) => map.py_repr(),
        }
    }
}

impl PyStr for Value {
    fn py_str(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            other => other.py_repr(),
        }
    }
}

impl serde::Serialize for Value {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::None => s.serialize_none(),
            Value::Bool(b) => s.serialize_bool(*b),
            Value::Int(i) => s.serialize_i64(*i),
            Value::Float(x) => s.serialize_f64(*x),
            Value::Str(v) => s.serialize_str(v),
            Value::List(items) => items.serialize(s),
            Value::Dict(map) => map.serialize(s),
        }
    }
}

// ---------------------------------------------------------------- output

/// Where `print` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// `print(*args, sep=sep, end=end, file=stream)` with each argument
/// already `str()`-ed.
pub fn print_to(stream: Stream, args: &[String], sep: &str, end: &str) {
    let text = format!("{}{end}", args.join(sep));
    write_stream(stream, &text);
}

/// `input(prompt)` where standard input is no terminal: the prompt on
/// stdout, then a line of `sys.stdin` without its `\n` (a `\r` before it
/// stays, as in CPython).
pub fn input(prompt: &str) -> Result<String, PyErr> {
    write_stream(Stream::Stdout, prompt);
    // Without a newline it would wait in the buffer while the user does.
    let _ = std::io::stdout().flush();
    let mut line = sys::stdin().readline()?;
    if line.is_empty() {
        return Err(PyErr::new("EOFError", "EOF when reading a line"));
    }
    if line.ends_with('\n') {
        line.pop();
    }
    Ok(line)
}

/// `print(text)`.
pub fn print(text: &str) {
    write_stream(Stream::Stdout, &format!("{text}\n"));
}

/// `print(text, file=sys.stderr)`.
pub fn eprint(text: &str) {
    write_stream(Stream::Stderr, &format!("{text}\n"));
}

#[cfg(test)]
thread_local! {
    /// rustport's own tests: what `write_stream` wrote while set.
    static CAPTURED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// rustport's own tests: runs `f` and returns what it wrote to stdout and
/// stderr, in order, instead of writing it.
#[cfg(test)]
pub(crate) fn captured(f: impl FnOnce()) -> String {
    CAPTURED.with_borrow_mut(|c| *c = Some(String::new()));
    f();
    CAPTURED.with_borrow_mut(|c| c.take()).unwrap_or_default()
}

/// Whether Rust would keep the end of `text` that Python shows at once on a
/// terminal: Python does so for a whole text with a `\n` or `\r` in it, Rust
/// only up to the last `\n`. A count in place (`\r10%`) before each
/// `time.sleep` would not be seen.
pub(crate) fn line_waits(text: &str) -> bool {
    !text.ends_with('\n') && text.contains(['\n', '\r'])
}

fn write_stream(stream: Stream, text: &str) {
    #[cfg(test)]
    if CAPTURED.with_borrow_mut(|c| c.as_mut().map(|c| c.push_str(text)).is_some()) {
        return;
    }
    // A closed pipe ends the program quietly, as Python's would with
    // BrokenPipeError at exit.
    let result = match stream {
        Stream::Stdout => {
            let mut out = std::io::stdout();
            out.write_all(text.as_bytes()).and_then(|()| {
                if line_waits(text) && std::io::IsTerminal::is_terminal(&out) {
                    out.flush()
                } else {
                    Ok(())
                }
            })
        }
        Stream::Stderr => std::io::stderr().write_all(text.as_bytes()),
    };
    if result.is_err() {
        sys::exit(1);
    }
}

/// `sys`: the program's arguments, standard streams and exit.
pub mod sys {
    use std::cell::RefCell;
    use std::io::Write;

    thread_local! {
        static SCRIPT: RefCell<String> = const { RefCell::new(String::new()) };
    }

    /// Sets what `sys.argv[0]` is: the original entry file's name
    /// (`main.py`). `main` calls it first.
    pub fn set_script(name: &str) {
        SCRIPT.with_borrow_mut(|s| *s = name.to_string());
    }

    /// `sys.argv`: the entry file's name, then the arguments.
    pub fn argv() -> Vec<String> {
        let mut out = vec![SCRIPT.with_borrow(|s| s.clone())];
        out.extend(std::env::args().skip(1));
        out
    }

    /// `sys.stdout.write(text)`.
    pub fn stdout_write(text: &str) {
        super::write_stream(super::Stream::Stdout, text);
    }

    /// `sys.stderr.write(text)`.
    pub fn stderr_write(text: &str) {
        super::write_stream(super::Stream::Stderr, text);
    }

    /// `sys.exit(code)`: flushes the streams and ends the program with the
    /// code (the system keeps its low 8 bits).
    pub fn exit(code: i64) -> ! {
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        std::process::exit(code as i32)
    }

    /// `sys.exit("message")`: the message on stderr, exit code 1.
    pub fn exit_message(message: &str) -> ! {
        let _ = std::io::stdout().flush();
        let _ = writeln!(std::io::stderr(), "{message}");
        exit(1)
    }

    /// `sys.stdin`.
    pub fn stdin() -> super::TextIO {
        super::TextIO::stdin()
    }

    /// `sys.stdout` as a stream object (`csv.writer(sys.stdout)`,
    /// `json.dump(x, sys.stdout)`).
    pub fn stdout() -> super::TextIO {
        super::TextIO::stdout()
    }

    /// `sys.stderr` as a stream object.
    pub fn stderr() -> super::TextIO {
        super::TextIO::stderr()
    }
}

// ---------------------------------------------------------------- files

/// `open(...)` and `sys.stdin`: a text stream. Reading decodes UTF-8
/// strictly (`utf-8-sig` drops a leading BOM) and translates `\r\n` and
/// `\r` to `\n` unless the file was opened with `newline=""`. The whole
/// input is read and decoded on the first read: a decoding error comes
/// then, with the byte position Python reports for inputs under 8 KiB.
/// Clones share the stream.
#[derive(Clone)]
pub struct TextIO {
    inner: Rc<RefCell<Stream0>>,
}

enum Source {
    File(std::fs::File),
    Stdin,
    Done,
}

/// Where a writable stream writes: a file `open` opened, or the program's
/// stdout or stderr (shared with `print`).
enum Sink {
    File(std::fs::File),
    Stream(Stream),
}

struct Stream0 {
    name: String,
    source: Source,
    writer: Option<Sink>,
    text: Option<Vec<char>>,
    at: usize,
    /// `newline=` of `open`: `None` makes every line break a `\n`, `""`
    /// ends a line at each and changes none, any other ends it only there.
    newline: Option<String>,
    strip_bom: bool,
}

impl Stream0 {
    /// Frees the text that was read to its end: standard input, which lives
    /// as long as the program, would keep four bytes for each character.
    fn clear(&mut self) {
        self.text = Some(Vec::new());
        self.at = 0;
    }
}

impl fmt::Debug for TextIO {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TextIO({})", self.inner.borrow().name)
    }
}

impl PartialEq for TextIO {
    fn eq(&self, other: &TextIO) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl TextIO {
    fn new(
        name: &str,
        source: Source,
        writer: Option<Sink>,
        newline: Option<&str>,
        encoding: &str,
    ) -> TextIO {
        TextIO {
            inner: Rc::new(RefCell::new(Stream0 {
                name: name.to_string(),
                source,
                writer,
                text: None,
                at: 0,
                newline: newline.map(str::to_string),
                strip_bom: encoding == "utf-8-sig",
            })),
        }
    }

    /// `sys.stdin`.
    pub fn stdin() -> TextIO {
        // Unlike a file's, its `\r` and `\r\n` stay: CPython opens it with
        // `newline="\n"` but on Windows. The doc comment of `TextIO` does
        // not say so, as every prompt holds it. One object for all who name
        // it: what one has read is gone for the next.
        thread_local! {
            static STDIN: TextIO = TextIO::new("<stdin>", Source::Stdin, None, Some("\n"), "utf-8");
        }
        STDIN.with(TextIO::clone)
    }

    /// `sys.stdout` as a stream to hand on (`csv.writer(sys.stdout)`):
    /// writes go where `print` writes, in the same order.
    pub fn stdout() -> TextIO {
        TextIO::new(
            "<stdout>",
            Source::Done,
            Some(Sink::Stream(Stream::Stdout)),
            None,
            "utf-8",
        )
    }

    /// `sys.stderr` as a stream to hand on.
    pub fn stderr() -> TextIO {
        TextIO::new(
            "<stderr>",
            Source::Done,
            Some(Sink::Stream(Stream::Stderr)),
            None,
            "utf-8",
        )
    }

    /// `io.StringIO(text, newline=newline)` for reading.
    pub fn from_text(text: &str, newline: Option<&str>) -> TextIO {
        let io = TextIO::new("<string>", Source::Done, None, newline, "utf-8");
        let text = if newline.is_none() {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.to_string()
        };
        io.inner.borrow_mut().text = Some(text.chars().collect());
        io
    }

    /// `open(path)`, `open(path, "r", encoding=..., newline=...)`: a file
    /// opened for reading (text). It only reads; `open(path, "w")`, `"a"`
    /// and `"x"` are [`TextIO::rt_open_write`]. Errors are Python's
    /// (`FileNotFoundError: [Errno 2] No such file or directory: 'x'`,
    /// `IsADirectoryError`).
    pub fn open(
        path: &str,
        encoding: Option<&str>,
        newline: Option<&str>,
    ) -> Result<TextIO, PyErr> {
        let encoding = encoding_name(encoding)?;
        let file = std::fs::File::open(path).map_err(|e| PyErr::os_error(&e, path))?;
        if file.metadata().map(|m| m.is_dir()).unwrap_or(false) {
            return Err(PyErr::os_error(
                &std::io::Error::from_raw_os_error(21),
                path,
            ));
        }
        Ok(TextIO::new(
            path,
            Source::File(file),
            None,
            newline,
            &encoding,
        ))
    }

    /// `open(path, mode, encoding=..., newline=...)` for the modes that
    /// change the file: `w` (empties it first), `a` (adds to the end) and
    /// `x` (only a new file), with or without `t`. Every runtime function
    /// that changes files has a name of its own starting with `rt_`, which
    /// no project name takes: only functions whose Python code changes
    /// files may call them. Errors are Python's (`FileExistsError`,
    /// `NotADirectoryError`).
    pub fn rt_open_write(
        path: &str,
        mode: &str,
        encoding: Option<&str>,
        newline: Option<&str>,
    ) -> Result<TextIO, PyErr> {
        let encoding = encoding_name(encoding)?;
        let mut options = std::fs::OpenOptions::new();
        match mode.replace('t', "").as_str() {
            "w" => options.write(true).create(true).truncate(true),
            "a" => options.append(true).create(true),
            "x" => options.write(true).create_new(true),
            other => {
                return Err(PyErr::value_error(format!(
                    "invalid mode: '{other}' (rt_open_write takes w, a or x; reading is py::TextIO::open)"
                )));
            }
        };
        let file = options.open(path).map_err(|e| PyErr::os_error(&e, path))?;
        Ok(TextIO::new(
            path,
            Source::Done,
            Some(Sink::File(file)),
            newline,
            &encoding,
        ))
    }

    /// The name Python shows (`<stdin>` or the path).
    pub fn name(&self) -> String {
        self.inner.borrow().name.clone()
    }

    /// Reads the whole file or standard input, once.
    fn read_source(&self) -> Result<(), PyErr> {
        let mut s = self.inner.borrow_mut();
        if s.text.is_some() {
            return Ok(());
        }
        let mut bytes = Vec::new();
        let source = std::mem::replace(&mut s.source, Source::Done);
        let read = match source {
            Source::File(mut f) => f.read_to_end(&mut bytes),
            Source::Stdin => std::io::stdin().read_to_end(&mut bytes),
            Source::Done => Ok(0),
        };
        let name = s.name.clone();
        read.map_err(|e| PyErr::os_error(&e, &name))?;
        let mut body: &[u8] = &bytes;
        if s.strip_bom && body.starts_with(&[0xEF, 0xBB, 0xBF]) {
            body = &body[3..];
        }
        let text = decode_utf8(body)?;
        let text = if s.newline.is_none() {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text
        };
        s.text = Some(text.chars().collect());
        Ok(())
    }

    /// `f.read()`: the rest of the stream.
    pub fn read(&self) -> Result<String, PyErr> {
        self.read_source()?;
        let mut s = self.inner.borrow_mut();
        let at = s.at;
        let text = s.text.as_ref().expect("loaded");
        let rest: String = text[at..].iter().collect();
        s.clear();
        Ok(rest)
    }

    /// `f.readline()`: the next line with its line break, `""` at the end.
    /// With `newline=""`, `\r`, `\n` and `\r\n` all end a line.
    pub fn readline(&self) -> Result<String, PyErr> {
        if matches!(self.inner.borrow().source, Source::Stdin) {
            // No further than the line: at a terminal the rest is not typed
            // yet, and the user waits for the answer to this one.
            let mut line = Vec::new();
            (std::io::stdin().lock().read_until(b'\n', &mut line))
                .map_err(|e| PyErr::os_error(&e, "<stdin>"))?;
            return decode_utf8(&line);
        }
        self.read_source()?;
        let mut s = self.inner.borrow_mut();
        let text = s.text.as_ref().expect("loaded");
        let ends = s.newline.as_deref().unwrap_or("\n");
        let mut end = s.at;
        let mut line = String::new();
        while end < text.len() {
            let c = text[end];
            line.push(c);
            end += 1;
            if !ends.is_empty() {
                if line.ends_with(ends) {
                    break;
                }
            } else if c == '\r' || c == '\n' {
                if c == '\r' && text.get(end) == Some(&'\n') {
                    line.push('\n');
                    end += 1;
                }
                break;
            }
        }
        let last = end == text.len();
        s.at = end;
        if last {
            s.clear();
        }
        Ok(line)
    }

    /// `for line in f`: every remaining line.
    pub fn lines(&self) -> Result<Vec<String>, PyErr> {
        let mut out = Vec::new();
        loop {
            let line = self.readline()?;
            if line.is_empty() {
                return Ok(out);
            }
            out.push(line);
        }
    }

    /// `f.write(text)`.
    pub fn write(&self, text: &str) -> Result<usize, PyErr> {
        let mut s = self.inner.borrow_mut();
        let name = s.name.clone();
        match s.writer.as_mut() {
            Some(Sink::File(file)) => file
                .write_all(text.as_bytes())
                .map(|_| len(text))
                .map_err(|e| PyErr::os_error(&e, &name)),
            Some(Sink::Stream(stream)) => {
                write_stream(*stream, text);
                Ok(len(text))
            }
            None => Err(PyErr::new("io.UnsupportedOperation", "not writable")),
        }
    }
}

/// The encoding `open` takes: `utf-8` (the default) or `utf-8-sig`, in
/// any spelling Python accepts (`UTF8`, `utf_8`).
fn encoding_name(encoding: Option<&str>) -> Result<String, PyErr> {
    let encoding = encoding
        .unwrap_or("utf-8")
        .to_ascii_lowercase()
        .replace('_', "-");
    match encoding.as_str() {
        "utf8" | "utf-8" => Ok("utf-8".to_string()),
        "utf-8-sig" | "utf8-sig" => Ok("utf-8-sig".to_string()),
        other => Err(PyErr::new(
            "LookupError",
            format!("unknown encoding (outside rustport v1): {other}"),
        )),
    }
}

/// UTF-8 bytes to text, or Python's `UnicodeDecodeError` (`'utf-8' codec
/// can't decode byte 0xff in position 3: invalid start byte`).
pub fn decode_utf8(bytes: &[u8]) -> Result<String, PyErr> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_string()),
        Err(e) => {
            let at = e.valid_up_to();
            let first = bytes[at];
            let (count, reason) = match e.error_len() {
                None => (bytes.len() - at, "unexpected end of data"),
                Some(n) => {
                    let start = matches!(first, 0x80..=0xC1 | 0xF5..=0xFF);
                    (
                        n,
                        if start {
                            "invalid start byte"
                        } else {
                            "invalid continuation byte"
                        },
                    )
                }
            };
            let what = if count <= 1 {
                format!("byte 0x{first:02x} in position {at}")
            } else {
                format!("bytes in position {at}-{}", at + count - 1)
            };
            Err(PyErr::new(
                "UnicodeDecodeError",
                format!("'utf-8' codec can't decode {what}: {reason}"),
            ))
        }
    }
}

/// `pathlib.Path`: kept as Python normalizes it (`a//b/` is `a/b`, `./x`
/// is `x`, the empty path is `.`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Path(String);

impl Path {
    pub fn new(path: &str) -> Path {
        let absolute = path.starts_with('/');
        // POSIX leaves `//` at the start to the system: pathlib keeps it
        // (`//a` and its parent `//`); three or more are one.
        let double = path.starts_with("//") && !path.starts_with("///");
        let parts: Vec<&str> = path
            .split('/')
            .filter(|p| !p.is_empty() && *p != ".")
            .collect();
        let body = parts.join("/");
        let text = if double {
            format!("//{body}")
        } else if absolute {
            format!("/{body}")
        } else if body.is_empty() {
            ".".to_string()
        } else {
            body
        };
        Path(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `p / part`.
    pub fn join(&self, part: &str) -> Path {
        if part.starts_with('/') || self.0 == "." {
            Path::new(part)
        } else {
            Path::new(&format!("{}/{part}", self.0))
        }
    }

    /// `p.name`.
    pub fn name(&self) -> String {
        if self.0 == "." || self.0.len() == self.root().len() {
            return String::new();
        }
        self.0.rsplit('/').next().unwrap_or("").to_string()
    }

    /// `p.suffix`.
    pub fn suffix(&self) -> String {
        let name = self.name();
        match name.rfind('.') {
            Some(at) if at > 0 && at < name.len() - 1 => name[at..].to_string(),
            _ => String::new(),
        }
    }

    /// `p.stem`.
    pub fn stem(&self) -> String {
        let name = self.name();
        let suffix = self.suffix();
        name[..name.len() - suffix.len()].to_string()
    }

    /// `p.parent`.
    pub fn parent(&self) -> Path {
        let root = self.root();
        let body = &self.0[root.len()..];
        match body.rfind('/') {
            Some(at) => Path(format!("{root}{}", &body[..at])),
            None if root.is_empty() => Path(".".into()),
            None => Path(root.to_string()),
        }
    }

    /// The anchor: `//`, `/` or nothing.
    fn root(&self) -> &'static str {
        if self.0.starts_with("//") {
            "//"
        } else if self.0.starts_with('/') {
            "/"
        } else {
            ""
        }
    }

    pub fn exists(&self) -> bool {
        std::path::Path::new(&self.0).exists()
    }

    pub fn is_file(&self) -> bool {
        std::path::Path::new(&self.0).is_file()
    }

    pub fn is_dir(&self) -> bool {
        std::path::Path::new(&self.0).is_dir()
    }

    /// `p.read_text(encoding=...)`: text with universal newlines.
    pub fn read_text(&self, encoding: Option<&str>) -> Result<String, PyErr> {
        TextIO::open(&self.0, encoding, None)?.read()
    }

    /// `p.write_text(text, encoding=...)`: the number of characters.
    /// (`rt_`: it changes files, see [`TextIO::rt_open_write`].)
    pub fn rt_write_text(&self, text: &str, encoding: Option<&str>) -> Result<usize, PyErr> {
        TextIO::rt_open_write(&self.0, "w", encoding, None)?.write(text)
    }

    /// `p.mkdir(parents=..., exist_ok=..., mode=...)`, as CPython does it:
    /// with `parents`, a missing parent is made first (and may exist); with
    /// `exist_ok`, a folder that exists is fine, a file is not
    /// (`FileExistsError: [Errno 17] File exists: 'p'`). `mode`
    /// (`Some(0o700)`) is the permission bits of `p` only; parents get the
    /// default 0o777, and the umask applies, as in CPython. (`rt_`: it
    /// changes files, see [`TextIO::rt_open_write`].)
    pub fn rt_mkdir(&self, parents: bool, exist_ok: bool, mode: Option<u32>) -> Result<(), PyErr> {
        use std::os::unix::fs::DirBuilderExt;
        check_folder_mode(&self.0, mode.unwrap_or(0o777))?;
        match std::fs::DirBuilder::new()
            .mode(mode.unwrap_or(0o777))
            .create(&self.0)
        {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let parent = self.parent();
                if !parents || parent == *self {
                    return Err(PyErr::os_error(&e, &self.0));
                }
                parent.rt_mkdir(true, true, None)?;
                self.rt_mkdir(false, exist_ok, mode)
            }
            Err(e) => {
                if !exist_ok || !self.is_dir() {
                    return Err(PyErr::os_error(&e, &self.0));
                }
                Ok(())
            }
        }
    }
}

// Issue #71: the most permission bits the program may give a folder it
// makes, from the Python original's `mkdir` calls (`None`: no cap; files
// are always made with 0o666). `src/main.rs` seals it before any module
// runs; a later call changes nothing. Not public: the prompt shows the
// public items only.
static FOLDER_MODE_CAP: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();

pub(crate) fn seal_mode_caps(folder: Option<u32>) {
    let _ = FOLDER_MODE_CAP.set(folder);
}

// Refuses `mode` past the cap right before the system call:
// `PermissionError: permission bits 0777 are more than the original
// program gives (0750): 'p'`.
fn check_folder_mode(path: &str, mode: u32) -> Result<(), PyErr> {
    match *FOLDER_MODE_CAP.get_or_init(|| None) {
        Some(cap) if mode & 0o7777 & !cap != 0 => Err(PyErr::new(
            "PermissionError",
            format!(
                "permission bits {:04o} are more than the original program gives ({cap:04o}): '{path}'",
                mode & 0o7777
            ),
        )),
        _ => Ok(()),
    }
}

/// `str(p)`.
impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl PyStr for Path {
    fn py_str(&self) -> String {
        self.0.clone()
    }
}

/// `repr(p)`: `PosixPath('x')`.
impl PyRepr for Path {
    fn py_repr(&self) -> String {
        format!("PosixPath({})", repr_str(&self.0))
    }
}

impl PyFormat for Path {
    fn py_format(&self, spec: &str) -> Result<String, PyErr> {
        self.0.py_format(spec)
    }
}
