//! Go's `fmt`: `Printf` and friends, by the rules of Go's own `fmt`
//! (format.go, print.go), with values handed over as [`V`].
//!
//! - Verbs: `%v %+v %d %s %q %x %X %o %O %b %c %U %e %E %f %F %g %G %t
//!   %T %%`, flags `# 0 + - space`, width and precision (`*` too) and
//!   argument indexes (`%[2]d`).
//! - Errors in the format come out as Go writes them: `%!d(string=x)`,
//!   `%!d(MISSING)`, `%!(EXTRA int=3)`, `%!(NOVERB)`, `%!(BADWIDTH)`.
//! - A value's `Error()` or `String()` is used for `%v %s %q %x %X`, as
//!   Go does; [`V::Named`] carries the text.
//! - Outside stage 4: `%p` and pointers below the top level (Go prints an
//!   address), `%x` and `%b` of floating point numbers, `%#v` beyond the
//!   basic types.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use super::errors::{self, Error, ErrorValue};
use super::io::Writer;
use super::os;
use super::strconv;
use super::{Ptr, unicode};

#[allow(unused_imports)]
pub use super::scan::{fscan, fscanf, fscanln, sscan, sscanf, sscanln};

/// A value as Go's `fmt` sees it: its kind, its Go type and what it holds.
#[derive(Debug, Clone)]
pub enum V {
    Bool(bool),
    /// A signed integer and its Go type (`int`, `int64`, `int32`).
    Int(i64, String),
    /// An unsigned integer and its Go type (`uint`, `uint8`).
    Uint(u64, String),
    /// A floating point number and its Go type (`float64`, `float32`).
    Float(f64, String),
    Str(String),
    /// `[]byte`.
    Bytes(Vec<u8>),
    /// A non-nil `error`.
    Error(Error),
    /// A value of a named type (`stock.Op`) over its underlying value,
    /// with the text its `String()` method gave, if it has one.
    Named(String, Option<String>, Box<V>),
    /// A struct: its Go type and its fields by Go name.
    Struct(String, Vec<(String, V)>),
    /// A slice or array: its Go type (`[]string`) and elements.
    Slice(String, Vec<V>),
    /// A map: its Go type and entries, printed in key order.
    Map(String, Vec<(V, V)>),
    /// A non-nil pointer and what it points at.
    Ptr(Box<V>),
    /// A nil pointer, slice, map, function or interface, by its Go type
    /// (empty for a nil interface such as a nil `error` or `any`).
    Nil(String),
}

impl V {
    /// A struct value: `go::fmt::V::strukt("stock.Item", vec![("Name",
    /// v(&self.name))])`.
    pub fn strukt(ty: &str, fields: Vec<(&str, V)>) -> V {
        V::Struct(
            ty.to_string(),
            fields
                .into_iter()
                .map(|(n, v)| (n.to_string(), v))
                .collect(),
        )
    }

    /// A value of a named type with a `String()` method.
    pub fn stringer(ty: &str, text: String, inner: V) -> V {
        V::Named(ty.to_string(), Some(text), Box::new(inner))
    }

    /// A value of a named type without one.
    pub fn named(ty: &str, inner: V) -> V {
        V::Named(ty.to_string(), None, Box::new(inner))
    }

    /// The Go type, as `%T` writes it.
    pub fn type_name(&self) -> String {
        match self {
            V::Bool(_) => "bool".into(),
            V::Int(_, t) | V::Uint(_, t) | V::Float(_, t) => t.clone(),
            V::Str(_) => "string".into(),
            V::Bytes(_) => "[]uint8".into(),
            V::Error(e) => e.type_name(),
            V::Named(t, _, _) | V::Struct(t, _) | V::Slice(t, _) | V::Map(t, _) => t.clone(),
            V::Ptr(inner) => format!("*{}", inner.type_name()),
            V::Nil(t) => t.clone(),
        }
    }

    fn is_string_kind(&self) -> bool {
        match self {
            V::Str(_) => true,
            V::Named(_, _, inner) => inner.is_string_kind(),
            _ => false,
        }
    }
}

/// What a Rust value is to `fmt`.
pub trait Value {
    fn value(&self) -> V;

    /// The value as an unexported field shows it: Go's `fmt` cannot call
    /// methods there, so a named type prints its underlying value.
    fn plain(&self) -> V {
        match self.value() {
            V::Named(t, _, inner) => V::Named(t, None, inner),
            other => other,
        }
    }

    /// The Go type of the Rust type, for the types of empty slices and
    /// maps.
    fn go_type() -> String
    where
        Self: Sized,
    {
        "interface {}".into()
    }
}

macro_rules! int_value {
    ($($t:ty => $name:expr, $variant:ident, $cast:ty;)*) => {$(
        impl Value for $t {
            fn value(&self) -> V {
                V::$variant(*self as $cast, $name.to_string())
            }
            fn go_type() -> String {
                $name.to_string()
            }
        }
    )*};
}

int_value! {
    i8 => "int8", Int, i64;
    i16 => "int16", Int, i64;
    i32 => "int32", Int, i64;
    i64 => "int", Int, i64;
    isize => "int", Int, i64;
    usize => "int", Int, i64;
    u8 => "uint8", Uint, u64;
    u16 => "uint16", Uint, u64;
    u32 => "uint32", Uint, u64;
    u64 => "uint", Uint, u64;
}

impl Value for f64 {
    fn value(&self) -> V {
        V::Float(*self, "float64".into())
    }
    fn go_type() -> String {
        "float64".into()
    }
}

impl Value for f32 {
    fn value(&self) -> V {
        V::Float(*self as f64, "float32".into())
    }
    fn go_type() -> String {
        "float32".into()
    }
}

impl Value for bool {
    fn value(&self) -> V {
        V::Bool(*self)
    }
    fn go_type() -> String {
        "bool".into()
    }
}

/// A Rust `char` is a Go rune (`int32`).
impl Value for char {
    fn value(&self) -> V {
        V::Int(*self as i64, "int32".into())
    }
    fn go_type() -> String {
        "int32".into()
    }
}

impl Value for str {
    fn value(&self) -> V {
        V::Str(self.to_string())
    }
}

impl Value for String {
    fn value(&self) -> V {
        V::Str(self.clone())
    }
    fn go_type() -> String {
        "string".into()
    }
}

impl Value for Error {
    fn value(&self) -> V {
        V::Error(self.clone())
    }
    fn go_type() -> String {
        "error".into()
    }
}

impl Value for V {
    fn value(&self) -> V {
        self.clone()
    }
}

impl<T: Value + ?Sized> Value for &T {
    fn value(&self) -> V {
        (**self).value()
    }
    fn plain(&self) -> V {
        (**self).plain()
    }
}

impl<T: Value + ?Sized> Value for &mut T {
    fn value(&self) -> V {
        (**self).value()
    }
    fn plain(&self) -> V {
        (**self).plain()
    }
}

impl<T: Value + ?Sized> Value for Box<T> {
    fn value(&self) -> V {
        (**self).value()
    }
    fn plain(&self) -> V {
        (**self).plain()
    }
}

/// `None` is Go's nil.
impl<T: Value> Value for Option<T> {
    fn value(&self) -> V {
        match self {
            Some(v) => v.value(),
            None => V::Nil(T::go_type()),
        }
    }
    fn plain(&self) -> V {
        match self {
            Some(v) => v.plain(),
            None => V::Nil(T::go_type()),
        }
    }
}

/// A `go::Ptr` prints as a pointer (`&{...}` for a struct at the top).
impl<T: Value> Value for Ptr<T> {
    fn value(&self) -> V {
        V::Ptr(Box::new(self.borrow().value()))
    }
}

impl<T: Value> Value for Vec<T> {
    fn value(&self) -> V {
        V::Slice(
            format!("[]{}", T::go_type()),
            self.iter().map(Value::value).collect(),
        )
    }
    fn go_type() -> String {
        format!("[]{}", T::go_type())
    }
}

impl<T: Value> Value for [T] {
    fn value(&self) -> V {
        V::Slice(
            format!("[]{}", T::go_type()),
            self.iter().map(Value::value).collect(),
        )
    }
}

impl<T: Value, const N: usize> Value for [T; N] {
    fn value(&self) -> V {
        V::Slice(
            format!("[{N}]{}", T::go_type()),
            self.iter().map(Value::value).collect(),
        )
    }
    fn go_type() -> String {
        format!("[{N}]{}", T::go_type())
    }
}

impl<K: Value, T: Value, S> Value for HashMap<K, T, S> {
    fn value(&self) -> V {
        V::Map(
            format!("map[{}]{}", K::go_type(), T::go_type()),
            self.iter().map(|(k, v)| (k.value(), v.value())).collect(),
        )
    }
    fn go_type() -> String {
        format!("map[{}]{}", K::go_type(), T::go_type())
    }
}

impl<K: Value, T: Value> Value for BTreeMap<K, T> {
    fn value(&self) -> V {
        V::Map(
            format!("map[{}]{}", K::go_type(), T::go_type()),
            self.iter().map(|(k, v)| (k.value(), v.value())).collect(),
        )
    }
    fn go_type() -> String {
        format!("map[{}]{}", K::go_type(), T::go_type())
    }
}

/// A `[]byte` argument (a `Vec<u8>` would print as `[]uint8`, the same for
/// `%v` but not for `%s`).
pub fn bytes(b: &[u8]) -> V {
    V::Bytes(b.to_vec())
}

const LDIGITS: &[u8] = b"0123456789abcdefx";
const UDIGITS: &[u8] = b"0123456789ABCDEFX";

#[derive(Debug, Clone, Copy, Default)]
struct Flags {
    wid_present: bool,
    prec_present: bool,
    minus: bool,
    plus: bool,
    sharp: bool,
    space: bool,
    zero: bool,
    plus_v: bool,
    sharp_v: bool,
    wid: usize,
    prec: usize,
}

/// One `Printf` and its output (Go's `pp` and `fmt` in one).
struct Printer {
    buf: Vec<u8>,
    f: Flags,
    /// Printing a value inside `%!verb(...)`: no methods are called.
    erroring: bool,
    /// The named type whose underlying value is being printed: a bad verb
    /// names it (`%!t(main.op=1)`), as Go's `p.value` does.
    named: Option<String>,
    /// `Errorf`: `%w` takes an error.
    wrap_errs: bool,
    wrapped: Vec<usize>,
    reordered: bool,
    good_arg_num: bool,
}

impl Printer {
    fn new() -> Printer {
        Printer {
            buf: Vec::new(),
            f: Flags::default(),
            erroring: false,
            named: None,
            wrap_errs: false,
            wrapped: Vec::new(),
            reordered: false,
            good_arg_num: true,
        }
    }

    fn write_padding(&mut self, n: usize) {
        let pad = if self.f.zero && !self.f.minus {
            b'0'
        } else {
            b' '
        };
        self.buf.extend(std::iter::repeat_n(pad, n));
    }

    /// Writes `b` padded to the width (counted in runes).
    fn pad(&mut self, b: &[u8]) {
        if !self.f.wid_present || self.f.wid == 0 {
            self.buf.extend_from_slice(b);
            return;
        }
        let runes = String::from_utf8_lossy(b).chars().count();
        let width = self.f.wid.saturating_sub(runes);
        if !self.f.minus {
            self.write_padding(width);
            self.buf.extend_from_slice(b);
        } else {
            self.buf.extend_from_slice(b);
            self.write_padding(width);
        }
    }

    fn pad_string(&mut self, s: &str) {
        self.pad(s.as_bytes());
    }

    fn fmt_boolean(&mut self, v: bool) {
        self.pad_string(if v { "true" } else { "false" });
    }

    /// `%U`: `U+0041`, with `#` also `'A'` when printable.
    fn fmt_unicode(&mut self, u: u64) {
        let mut prec = 4;
        if self.f.prec_present && self.f.prec > 4 {
            prec = self.f.prec;
        }
        let mut s = format!("{u:X}");
        while s.len() < prec {
            s.insert(0, '0');
        }
        let mut out = format!("U+{s}");
        if self.f.sharp && u <= 0x10FFFF && unicode::is_print(u as i32) {
            if let Some(c) = char::from_u32(u as u32) {
                out.push_str(" '");
                out.push(c);
                out.push('\'');
            }
        }
        let old = self.f.zero;
        self.f.zero = false;
        self.pad_string(&out);
        self.f.zero = old;
    }

    fn fmt_integer(&mut self, u: u64, base: u64, is_signed: bool, verb: char, digits: &[u8]) {
        let negative = is_signed && (u as i64) < 0;
        let mut u = if negative {
            (u as i64).unsigned_abs()
        } else {
            u
        };
        let mut prec = 0usize;
        if self.f.prec_present {
            prec = self.f.prec;
            if prec == 0 && u == 0 {
                let old = self.f.zero;
                self.f.zero = false;
                self.write_padding(self.f.wid);
                self.f.zero = old;
                return;
            }
        } else if self.f.zero && !self.f.minus && self.f.wid_present {
            prec = self.f.wid;
            if negative || self.f.plus || self.f.space {
                prec = prec.saturating_sub(1);
            }
        }
        let mut out: Vec<u8> = Vec::new();
        while u >= base {
            out.push(digits[(u % base) as usize]);
            u /= base;
        }
        out.push(digits[u as usize]);
        while out.len() < prec {
            out.push(b'0');
        }
        if self.f.sharp {
            match base {
                2 => out.extend_from_slice(b"b0"),
                8 => {
                    if out.last() != Some(&b'0') {
                        out.push(b'0');
                    }
                }
                16 => {
                    out.push(digits[16]);
                    out.push(b'0');
                }
                _ => {}
            }
        }
        if verb == 'O' {
            out.extend_from_slice(b"o0");
        }
        if negative {
            out.push(b'-');
        } else if self.f.plus {
            out.push(b'+');
        } else if self.f.space {
            out.push(b' ');
        }
        out.reverse();
        let old = self.f.zero;
        self.f.zero = false;
        self.pad(&out);
        self.f.zero = old;
    }

    /// Cuts a string to the precision, counted in runes.
    fn truncate<'a>(&self, s: &'a str) -> &'a str {
        if self.f.prec_present {
            if let Some((i, _)) = s.char_indices().nth(self.f.prec) {
                return &s[..i];
            }
        }
        s
    }

    fn fmt_s(&mut self, s: &str) {
        let s = self.truncate(s).to_string();
        self.pad_string(&s);
    }

    /// `%x` of a string or bytes.
    fn fmt_sbx(&mut self, b: &[u8], digits: &[u8]) {
        let mut length = b.len();
        if self.f.prec_present && self.f.prec < length {
            length = self.f.prec;
        }
        let mut width = 2 * length;
        if width > 0 {
            if self.f.space {
                if self.f.sharp {
                    width *= 2;
                }
                width += length - 1;
            } else if self.f.sharp {
                width += 2;
            }
        } else {
            if self.f.wid_present {
                self.write_padding(self.f.wid);
            }
            return;
        }
        if self.f.wid_present && self.f.wid > width && !self.f.minus {
            self.write_padding(self.f.wid - width);
        }
        if self.f.sharp {
            self.buf.push(b'0');
            self.buf.push(digits[16]);
        }
        for (i, &c) in b[..length].iter().enumerate() {
            if self.f.space && i > 0 {
                self.buf.push(b' ');
                if self.f.sharp {
                    self.buf.push(b'0');
                    self.buf.push(digits[16]);
                }
            }
            self.buf.push(digits[(c >> 4) as usize]);
            self.buf.push(digits[(c & 0xF) as usize]);
        }
        if self.f.wid_present && self.f.wid > width && self.f.minus {
            self.write_padding(self.f.wid - width);
        }
    }

    fn fmt_q(&mut self, s: &str) {
        let s = self.truncate(s);
        if self.f.sharp && strconv::can_backquote(s) {
            let quoted = format!("`{s}`");
            self.pad_string(&quoted);
            return;
        }
        let quoted = if self.f.plus {
            strconv::quote_to_ascii(s)
        } else {
            strconv::quote(s)
        };
        self.pad_string(&quoted);
    }

    fn fmt_c(&mut self, c: u64) {
        let r = if c > 0x10FFFF {
            '\u{FFFD}'
        } else {
            char::from_u32(c as u32).unwrap_or('\u{FFFD}')
        };
        let mut b = [0u8; 4];
        let s = r.encode_utf8(&mut b).to_string();
        self.pad_string(&s);
    }

    fn fmt_qc(&mut self, c: u64) {
        let r = if c > 0x10FFFF { 0xFFFD } else { c as i32 };
        let quoted = if self.f.plus {
            strconv::quote_rune_to_ascii(r)
        } else {
            strconv::quote_rune(r)
        };
        self.pad_string(&quoted);
    }

    fn fmt_float_f(&mut self, v: f64, size: u32, verb: char, prec: i64) {
        let prec = if self.f.prec_present {
            self.f.prec as i64
        } else {
            prec
        };
        let formatted = strconv::format_float(v, verb as u8, prec, size);
        let mut num: Vec<u8> = Vec::with_capacity(formatted.len() + 1);
        if formatted.starts_with('-') || formatted.starts_with('+') {
            num.extend_from_slice(formatted.as_bytes());
        } else {
            num.push(b'+');
            num.extend_from_slice(formatted.as_bytes());
        }
        if self.f.space && num[0] == b'+' && !self.f.plus {
            num[0] = b' ';
        }
        if num[1] == b'I' || num[1] == b'N' {
            let old = self.f.zero;
            self.f.zero = false;
            if num[1] == b'N' && !self.f.space && !self.f.plus {
                num.remove(0);
            }
            self.pad(&num);
            self.f.zero = old;
            return;
        }
        if self.f.sharp && verb != 'b' {
            let mut digits: i64 = 0;
            if matches!(verb, 'v' | 'g' | 'G' | 'x') {
                digits = prec;
                if digits == -1 {
                    digits = 6;
                }
            }
            let mut tail: Vec<u8> = Vec::new();
            let mut has_point = false;
            let mut saw_nonzero = false;
            let mut i = 1;
            while i < num.len() {
                match num[i] {
                    b'.' => has_point = true,
                    b'p' | b'P' => {
                        tail.extend_from_slice(&num[i..]);
                        num.truncate(i);
                        break;
                    }
                    b'e' | b'E' if verb != 'x' && verb != 'X' => {
                        tail.extend_from_slice(&num[i..]);
                        num.truncate(i);
                        break;
                    }
                    c => {
                        if c != b'0' {
                            saw_nonzero = true;
                        }
                        if saw_nonzero {
                            digits -= 1;
                        }
                    }
                }
                i += 1;
            }
            if !has_point {
                if num.len() == 2 && num[1] == b'0' {
                    digits -= 1;
                }
                num.push(b'.');
            }
            while digits > 0 {
                num.push(b'0');
                digits -= 1;
            }
            num.extend_from_slice(&tail);
        }
        if self.f.plus || num[0] != b'+' {
            if self.f.zero && !self.f.minus && self.f.wid_present && self.f.wid > num.len() {
                self.buf.push(num[0]);
                self.write_padding(self.f.wid - num.len());
                self.buf.extend_from_slice(&num[1..]);
                return;
            }
            self.pad(&num);
            return;
        }
        let rest = num[1..].to_vec();
        self.pad(&rest);
    }

    // The pp level: verbs by kind.

    fn bad_verb(&mut self, verb: char, arg: Option<&V>) {
        self.erroring = true;
        self.buf.extend_from_slice(b"%!");
        let mut b = [0u8; 4];
        self.buf
            .extend_from_slice(verb.encode_utf8(&mut b).as_bytes());
        self.buf.push(b'(');
        match arg {
            Some(V::Nil(t)) if t.is_empty() => self.buf.extend_from_slice(b"<nil>"),
            Some(a) => {
                let name = self.named.take().unwrap_or_else(|| a.type_name());
                self.buf.extend_from_slice(name.as_bytes());
                self.buf.push(b'=');
                self.print_arg(a, 'v');
            }
            None => self.buf.extend_from_slice(b"<nil>"),
        }
        self.buf.push(b')');
        self.erroring = false;
    }

    fn fmt_bool(&mut self, v: bool, verb: char, arg: &V) {
        match verb {
            't' | 'v' => self.fmt_boolean(v),
            _ => self.bad_verb(verb, Some(arg)),
        }
    }

    fn fmt_int(&mut self, v: u64, is_signed: bool, verb: char, arg: &V) {
        match verb {
            'v' | 'd' => self.fmt_integer(v, 10, is_signed, verb, LDIGITS),
            'b' => self.fmt_integer(v, 2, is_signed, verb, LDIGITS),
            'o' | 'O' => self.fmt_integer(v, 8, is_signed, verb, LDIGITS),
            'x' => self.fmt_integer(v, 16, is_signed, verb, LDIGITS),
            'X' => self.fmt_integer(v, 16, is_signed, verb, UDIGITS),
            'c' => self.fmt_c(v),
            'q' => self.fmt_qc(v),
            'U' => self.fmt_unicode(v),
            _ => self.bad_verb(verb, Some(arg)),
        }
    }

    fn fmt_float(&mut self, v: f64, size: u32, verb: char, arg: &V) {
        match verb {
            'v' => self.fmt_float_f(v, size, 'g', -1),
            'g' | 'G' => self.fmt_float_f(v, size, verb, -1),
            'f' | 'e' | 'E' | 'F' => self.fmt_float_f(v, size, verb, 6),
            _ => self.bad_verb(verb, Some(arg)),
        }
    }

    fn fmt_string(&mut self, v: &str, verb: char, arg: &V) {
        match verb {
            'v' => {
                if self.f.sharp_v {
                    self.fmt_q(v)
                } else {
                    self.fmt_s(v)
                }
            }
            's' => self.fmt_s(v),
            'x' => self.fmt_sbx(v.as_bytes(), LDIGITS),
            'X' => self.fmt_sbx(v.as_bytes(), UDIGITS),
            'q' => self.fmt_q(v),
            _ => self.bad_verb(verb, Some(arg)),
        }
    }

    fn fmt_bytes(&mut self, v: &[u8], verb: char, type_name: &str, arg: &V) {
        match verb {
            'v' | 'd' => {
                if self.f.sharp_v {
                    self.buf.extend_from_slice(type_name.as_bytes());
                    self.buf.push(b'{');
                    for (i, c) in v.iter().enumerate() {
                        if i > 0 {
                            self.buf.extend_from_slice(b", ");
                        }
                        let s = format!("0x{c:x}");
                        self.buf.extend_from_slice(s.as_bytes());
                    }
                    self.buf.push(b'}');
                } else {
                    self.buf.push(b'[');
                    for (i, &c) in v.iter().enumerate() {
                        if i > 0 {
                            self.buf.push(b' ');
                        }
                        self.fmt_integer(c as u64, 10, false, verb, LDIGITS);
                    }
                    self.buf.push(b']');
                }
            }
            's' => {
                let s = String::from_utf8_lossy(v).into_owned();
                self.fmt_s(&s)
            }
            'x' => self.fmt_sbx(v, LDIGITS),
            'X' => self.fmt_sbx(v, UDIGITS),
            'q' => {
                let s = String::from_utf8_lossy(v).into_owned();
                self.fmt_q(&s)
            }
            _ => {
                let elems: Vec<V> = v
                    .iter()
                    .map(|&c| V::Uint(c as u64, "uint8".into()))
                    .collect();
                let _ = arg;
                self.print_value(&V::Slice(type_name.into(), elems), verb, 0)
            }
        }
    }

    /// `Error()` and `String()` for the verbs that take a string.
    fn handle_methods(&mut self, arg: &V, verb: char) -> bool {
        if self.erroring {
            return false;
        }
        let mut verb = verb;
        if verb == 'w' {
            if !matches!(arg, V::Error(_)) || !self.wrap_errs {
                self.bad_verb(verb, Some(arg));
                return true;
            }
            verb = 'v';
        }
        if self.f.sharp_v {
            return false;
        }
        if matches!(verb, 'v' | 's' | 'x' | 'X' | 'q') {
            match arg {
                V::Error(e) => {
                    let text = e.error();
                    self.fmt_string(&text, verb, arg);
                    return true;
                }
                V::Named(_, Some(text), _) => {
                    let text = text.clone();
                    self.fmt_string(&text, verb, arg);
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn print_arg(&mut self, arg: &V, verb: char) {
        if matches!(arg, V::Nil(t) if t.is_empty()) {
            match verb {
                'T' | 'v' => self.pad_string("<nil>"),
                _ => self.bad_verb(verb, Some(arg)),
            }
            return;
        }
        if verb == 'T' {
            let name = arg.type_name();
            self.fmt_s(&name);
            return;
        }
        match arg {
            V::Bool(b) => self.fmt_bool(*b, verb, arg),
            V::Int(i, _) => self.fmt_int(*i as u64, true, verb, arg),
            V::Uint(u, _) => self.fmt_int(*u, false, verb, arg),
            V::Float(f, t) => {
                let size = if t == "float32" { 32 } else { 64 };
                self.fmt_float(*f, size, verb, arg)
            }
            V::Str(s) => self.fmt_string(s, verb, arg),
            V::Bytes(b) => self.fmt_bytes(b, verb, "[]byte", arg),
            _ => {
                if !self.handle_methods(arg, verb) {
                    self.print_value(arg, verb, 0);
                }
            }
        }
    }

    fn print_value(&mut self, value: &V, verb: char, depth: usize) {
        if depth > 0 && self.handle_methods(value, verb) {
            return;
        }
        match value {
            V::Bool(b) => self.fmt_bool(*b, verb, value),
            V::Int(i, _) => self.fmt_int(*i as u64, true, verb, value),
            V::Uint(u, _) => self.fmt_int(*u, false, verb, value),
            V::Float(f, t) => {
                let size = if t == "float32" { 32 } else { 64 };
                self.fmt_float(*f, size, verb, value)
            }
            V::Str(s) => self.fmt_string(s, verb, value),
            V::Bytes(b) => self.fmt_bytes(b, verb, "[]byte", value),
            V::Error(e) => {
                // A verb that takes no string: Go prints the error's own
                // value, `&{text}` for errors.New's `*errorString`.
                let text = V::Str(e.error());
                self.buf.extend_from_slice(b"&{");
                self.print_value(&text, verb, depth + 1);
                self.buf.push(b'}');
            }
            V::Named(t, _, inner) => {
                self.named = Some(t.clone());
                self.print_value(inner, verb, depth + 1);
                self.named = None;
            }
            V::Map(..) | V::Struct(..) | V::Slice(..) | V::Ptr(..) if self.named.is_some() => {
                // The named type is this value's own, not its elements'.
                self.named = None;
                self.print_value(value, verb, depth);
            }
            V::Map(ty, entries) => {
                if self.f.sharp_v {
                    self.buf.extend_from_slice(ty.as_bytes());
                    self.buf.push(b'{');
                } else {
                    self.buf.extend_from_slice(b"map[");
                }
                let mut sorted: Vec<&(V, V)> = entries.iter().collect();
                sorted.sort_by(|a, b| compare(&a.0, &b.0));
                for (i, (k, v)) in sorted.into_iter().enumerate() {
                    if i > 0 {
                        if self.f.sharp_v {
                            self.buf.extend_from_slice(b", ");
                        } else {
                            self.buf.push(b' ');
                        }
                    }
                    self.print_value(k, verb, depth + 1);
                    self.buf.push(b':');
                    self.print_value(v, verb, depth + 1);
                }
                self.buf.push(if self.f.sharp_v { b'}' } else { b']' });
            }
            V::Struct(ty, fields) => {
                if self.f.sharp_v {
                    self.buf.extend_from_slice(ty.as_bytes());
                }
                self.buf.push(b'{');
                for (i, (name, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        if self.f.sharp_v {
                            self.buf.extend_from_slice(b", ");
                        } else {
                            self.buf.push(b' ');
                        }
                    }
                    if self.f.plus_v || self.f.sharp_v {
                        self.buf.extend_from_slice(name.as_bytes());
                        self.buf.push(b':');
                    }
                    self.print_value(v, verb, depth + 1);
                }
                self.buf.push(b'}');
            }
            V::Slice(ty, elems) => {
                if matches!(verb, 's' | 'q' | 'x' | 'X')
                    && (ty.ends_with("]uint8") || ty.ends_with("]byte"))
                {
                    let bytes: Vec<u8> = elems
                        .iter()
                        .map(|e| match e {
                            V::Uint(u, _) => *u as u8,
                            _ => 0,
                        })
                        .collect();
                    self.fmt_bytes(&bytes, verb, ty, value);
                    return;
                }
                if self.f.sharp_v {
                    self.buf.extend_from_slice(ty.as_bytes());
                    self.buf.push(b'{');
                    for (i, e) in elems.iter().enumerate() {
                        if i > 0 {
                            self.buf.extend_from_slice(b", ");
                        }
                        self.print_value(e, verb, depth + 1);
                    }
                    self.buf.push(b'}');
                } else {
                    self.buf.push(b'[');
                    for (i, e) in elems.iter().enumerate() {
                        if i > 0 {
                            self.buf.push(b' ');
                        }
                        self.print_value(e, verb, depth + 1);
                    }
                    self.buf.push(b']');
                }
            }
            V::Ptr(inner) => {
                if depth == 0 && matches!(**inner, V::Struct(..) | V::Slice(..) | V::Map(..)) {
                    self.buf.push(b'&');
                    self.print_value(inner, verb, depth + 1);
                    return;
                }
                // Go prints the address here: outside stage 4.
                self.pad_string("0xc000010000");
            }
            V::Nil(t) if t.is_empty() => {
                // A nil interface inside a value: written as is.
                self.buf.extend_from_slice(b"<nil>");
            }
            V::Nil(t) => {
                if t.starts_with("[]") {
                    self.print_value(&V::Slice(t.clone(), Vec::new()), verb, depth)
                } else if t.starts_with("map[") {
                    self.print_value(&V::Map(t.clone(), Vec::new()), verb, depth)
                } else {
                    match verb {
                        'v' => self.pad_string("<nil>"),
                        _ => self.bad_verb(verb, Some(value)),
                    }
                }
            }
        }
    }

    fn arg_number(
        &mut self,
        arg_num: usize,
        format: &[u8],
        i: usize,
        num_args: usize,
    ) -> (usize, usize, bool) {
        if format.len() <= i || format[i] != b'[' {
            return (arg_num, i, false);
        }
        self.reordered = true;
        let (index, wid, ok) = parse_arg_number(&format[i..]);
        if ok && index >= 0 && (index as usize) < num_args {
            return (index as usize, i + wid, true);
        }
        self.good_arg_num = false;
        (arg_num, i + wid, ok)
    }

    fn do_printf(&mut self, format: &str, a: &[V]) {
        let format = format.as_bytes();
        let end = format.len();
        let mut arg_num = 0usize;
        let mut after_index;
        self.reordered = false;
        let mut i = 0usize;
        'format: while i < end {
            self.good_arg_num = true;
            let lasti = i;
            while i < end && format[i] != b'%' {
                i += 1;
            }
            if i > lasti {
                self.buf.extend_from_slice(&format[lasti..i]);
            }
            if i >= end {
                break;
            }
            i += 1;
            self.f = Flags::default();
            'simple: while i < end {
                let c = format[i];
                match c {
                    b'#' => self.f.sharp = true,
                    b'0' => self.f.zero = true,
                    b'+' => self.f.plus = true,
                    b'-' => self.f.minus = true,
                    b' ' => self.f.space = true,
                    _ => {
                        if c.is_ascii_lowercase() && arg_num < a.len() {
                            if c == b'w' {
                                self.wrapped.push(arg_num);
                            }
                            if c == b'v' || c == b'w' {
                                self.f.sharp_v = self.f.sharp;
                                self.f.sharp = false;
                                self.f.plus_v = self.f.plus;
                                self.f.plus = false;
                            }
                            self.print_arg(&a[arg_num], c as char);
                            arg_num += 1;
                            i += 1;
                            continue 'format;
                        }
                        break 'simple;
                    }
                }
                i += 1;
            }
            let (n, ni, found) = self.arg_number(arg_num, format, i, a.len());
            arg_num = n;
            i = ni;
            after_index = found;
            if i < end && format[i] == b'*' {
                i += 1;
                let (num, is_int, next) = int_from_arg(a, arg_num);
                arg_num = next;
                self.f.wid_present = is_int;
                if !is_int {
                    self.buf.extend_from_slice(b"%!(BADWIDTH)");
                }
                if num < 0 {
                    self.f.wid = num.unsigned_abs() as usize;
                    self.f.minus = true;
                    self.f.zero = false;
                } else {
                    self.f.wid = num as usize;
                }
                after_index = false;
            } else {
                let (num, is_num, next) = parse_num(format, i, end);
                self.f.wid = num;
                self.f.wid_present = is_num;
                i = next;
                if after_index && self.f.wid_present {
                    self.good_arg_num = false;
                }
            }
            if i + 1 < end && format[i] == b'.' {
                i += 1;
                if after_index {
                    self.good_arg_num = false;
                }
                let (n, ni, found) = self.arg_number(arg_num, format, i, a.len());
                arg_num = n;
                i = ni;
                after_index = found;
                if i < end && format[i] == b'*' {
                    i += 1;
                    let (num, is_int, next) = int_from_arg(a, arg_num);
                    arg_num = next;
                    self.f.prec_present = is_int;
                    if num < 0 {
                        self.f.prec = 0;
                        self.f.prec_present = false;
                    } else {
                        self.f.prec = num as usize;
                    }
                    if !self.f.prec_present {
                        self.buf.extend_from_slice(b"%!(BADPREC)");
                    }
                    after_index = false;
                } else {
                    let (num, is_num, next) = parse_num(format, i, end);
                    self.f.prec = if is_num { num } else { 0 };
                    self.f.prec_present = true;
                    i = next;
                }
            }
            if !after_index {
                let (n, ni, found) = self.arg_number(arg_num, format, i, a.len());
                arg_num = n;
                i = ni;
                let _ = found;
            }
            if i >= end {
                self.buf.extend_from_slice(b"%!(NOVERB)");
                break;
            }
            let rest = &format[i..];
            let verb = std::str::from_utf8(rest)
                .ok()
                .and_then(|s| s.chars().next())
                .or_else(|| {
                    String::from_utf8_lossy(&rest[..rest.len().min(4)])
                        .chars()
                        .next()
                })
                .unwrap_or('\u{FFFD}');
            i += verb.len_utf8().min(rest.len());
            if verb == '%' {
                self.buf.push(b'%');
            } else if !self.good_arg_num {
                self.bad_arg_num(verb);
            } else if arg_num >= a.len() {
                self.missing_arg(verb);
            } else {
                if verb == 'w' {
                    self.wrapped.push(arg_num);
                }
                if verb == 'v' || verb == 'w' {
                    self.f.sharp_v = self.f.sharp;
                    self.f.sharp = false;
                    self.f.plus_v = self.f.plus;
                    self.f.plus = false;
                }
                self.print_arg(&a[arg_num], verb);
                arg_num += 1;
            }
        }
        if !self.reordered && arg_num < a.len() {
            self.f = Flags::default();
            self.buf.extend_from_slice(b"%!(EXTRA ");
            for (k, arg) in a[arg_num..].iter().enumerate() {
                if k > 0 {
                    self.buf.extend_from_slice(b", ");
                }
                if matches!(arg, V::Nil(t) if t.is_empty()) {
                    self.buf.extend_from_slice(b"<nil>");
                } else {
                    let name = arg.type_name();
                    self.buf.extend_from_slice(name.as_bytes());
                    self.buf.push(b'=');
                    self.print_arg(arg, 'v');
                }
            }
            self.buf.push(b')');
        }
    }

    fn bad_arg_num(&mut self, verb: char) {
        let s = format!("%!{verb}(BADINDEX)");
        self.buf.extend_from_slice(s.as_bytes());
    }

    fn missing_arg(&mut self, verb: char) {
        let s = format!("%!{verb}(MISSING)");
        self.buf.extend_from_slice(s.as_bytes());
    }

    fn do_print(&mut self, a: &[V]) {
        let mut prev_string = false;
        for (k, arg) in a.iter().enumerate() {
            let is_string = arg.is_string_kind();
            if k > 0 && !is_string && !prev_string {
                self.buf.push(b' ');
            }
            self.print_arg(arg, 'v');
            prev_string = is_string;
        }
    }

    fn do_println(&mut self, a: &[V]) {
        for (k, arg) in a.iter().enumerate() {
            if k > 0 {
                self.buf.push(b' ');
            }
            self.print_arg(arg, 'v');
        }
        self.buf.push(b'\n');
    }
}

/// `[n]`: the zero-based index, the bytes read and whether it parsed.
fn parse_arg_number(format: &[u8]) -> (i64, usize, bool) {
    if format.len() < 3 {
        return (0, 1, false);
    }
    for i in 1..format.len() {
        if format[i] == b']' {
            let (width, ok, newi) = parse_num(format, 1, i);
            if !ok || newi != i {
                return (0, i + 1, false);
            }
            return (width as i64 - 1, i + 1, true);
        }
    }
    (0, 1, false)
}

fn too_large(x: usize) -> bool {
    x > 1_000_000
}

fn parse_num(s: &[u8], start: usize, end: usize) -> (usize, bool, usize) {
    if start >= end {
        return (0, false, end);
    }
    let mut num = 0usize;
    let mut is_num = false;
    let mut i = start;
    while i < end && s[i].is_ascii_digit() {
        if too_large(num) {
            return (0, false, end);
        }
        num = num * 10 + (s[i] - b'0') as usize;
        is_num = true;
        i += 1;
    }
    (num, is_num, i)
}

/// `*` width or precision from the arguments: an integer, else not.
fn int_from_arg(a: &[V], arg_num: usize) -> (i64, bool, usize) {
    if arg_num >= a.len() {
        return (0, false, arg_num);
    }
    let (mut num, mut is_int) = match &a[arg_num] {
        V::Int(i, _) => (*i, true),
        V::Uint(u, _) if *u <= i64::MAX as u64 => (*u as i64, true),
        V::Named(_, _, inner) => match **inner {
            V::Int(i, _) => (i, true),
            V::Uint(u, _) if u <= i64::MAX as u64 => (u as i64, true),
            _ => (0, false),
        },
        _ => (0, false),
    };
    if too_large(num.unsigned_abs() as usize) {
        num = 0;
        is_int = false;
    }
    (num, is_int, arg_num + 1)
}

/// Go's map key order (internal/fmtsort): numbers by value (NaN first),
/// strings bytewise, false before true, structs and arrays field by field.
pub fn compare(a: &V, b: &V) -> Ordering {
    match (a, b) {
        (V::Int(x, _), V::Int(y, _)) => x.cmp(y),
        (V::Uint(x, _), V::Uint(y, _)) => x.cmp(y),
        (V::Float(x, _), V::Float(y, _)) => match (x.is_nan(), y.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        },
        (V::Str(x), V::Str(y)) => x.as_bytes().cmp(y.as_bytes()),
        (V::Bool(x), V::Bool(y)) => x.cmp(y),
        (V::Named(_, _, x), V::Named(_, _, y)) => compare(x, y),
        (V::Struct(_, x), V::Struct(_, y)) => x
            .iter()
            .zip(y)
            .map(|((_, p), (_, q))| compare(p, q))
            .find(|o| *o != Ordering::Equal)
            .unwrap_or(Ordering::Equal),
        (V::Slice(_, x), V::Slice(_, y)) => x
            .iter()
            .zip(y)
            .map(|(p, q)| compare(p, q))
            .find(|o| *o != Ordering::Equal)
            .unwrap_or(Ordering::Equal),
        _ => Ordering::Equal,
    }
}

fn finish(p: Printer) -> String {
    String::from_utf8_lossy(&p.buf).into_owned()
}

/// `fmt.Sprintf(format, a...)`.
pub fn sprintf(format: &str, a: &[V]) -> String {
    let mut p = Printer::new();
    p.do_printf(format, a);
    finish(p)
}

/// `fmt.Sprint(a...)`: a space between operands when neither is a
/// string.
pub fn sprint(a: &[V]) -> String {
    let mut p = Printer::new();
    p.do_print(a);
    finish(p)
}

/// `fmt.Sprintln(a...)`: spaces between operands and a newline.
pub fn sprintln(a: &[V]) -> String {
    let mut p = Printer::new();
    p.do_println(a);
    finish(p)
}

fn write_out(w: &mut dyn Writer, p: Printer) -> (usize, Option<Error>) {
    w.write(&p.buf)
}

/// `fmt.Fprintf(w, format, a...)`.
pub fn fprintf(w: &mut dyn Writer, format: &str, a: &[V]) -> (usize, Option<Error>) {
    let mut p = Printer::new();
    p.do_printf(format, a);
    write_out(w, p)
}

/// `fmt.Fprint(w, a...)`.
pub fn fprint(w: &mut dyn Writer, a: &[V]) -> (usize, Option<Error>) {
    let mut p = Printer::new();
    p.do_print(a);
    write_out(w, p)
}

/// `fmt.Fprintln(w, a...)`.
pub fn fprintln(w: &mut dyn Writer, a: &[V]) -> (usize, Option<Error>) {
    let mut p = Printer::new();
    p.do_println(a);
    write_out(w, p)
}

/// `fmt.Printf(format, a...)`: to `os.Stdout`, which Go does not buffer.
pub fn printf(format: &str, a: &[V]) -> (usize, Option<Error>) {
    fprintf(&mut os::stdout(), format, a)
}

/// `fmt.Print(a...)`.
pub fn print(a: &[V]) -> (usize, Option<Error>) {
    fprint(&mut os::stdout(), a)
}

/// `fmt.Println(a...)`.
pub fn println(a: &[V]) -> (usize, Option<Error>) {
    fprintln(&mut os::stdout(), a)
}

/// What `fmt.Errorf` makes with one `%w`: `*fmt.wrapError`.
struct WrapError {
    msg: String,
    err: Option<Error>,
}

impl ErrorValue for WrapError {
    fn error(&self) -> String {
        self.msg.clone()
    }
    fn unwrap(&self) -> Option<Error> {
        self.err.clone()
    }
    fn type_name(&self) -> String {
        "*fmt.wrapError".into()
    }
}

/// What `fmt.Errorf` makes with several `%w`: `*fmt.wrapErrors`.
struct WrapErrors {
    msg: String,
    errs: Vec<Error>,
}

impl ErrorValue for WrapErrors {
    fn error(&self) -> String {
        self.msg.clone()
    }
    fn unwrap_all(&self) -> Vec<Error> {
        self.errs.clone()
    }
    fn type_name(&self) -> String {
        "*fmt.wrapErrors".into()
    }
}

/// `fmt.Errorf(format, a...)`: the message, wrapping the errors `%w`
/// names (`errors.Is` and `errors.Unwrap` find them).
pub fn errorf(format: &str, a: &[V]) -> Error {
    let mut p = Printer::new();
    p.wrap_errs = true;
    p.do_printf(format, a);
    let mut wrapped = p.wrapped.clone();
    let reordered = p.reordered;
    let msg = finish(p);
    let err_at = |i: usize| match a.get(i) {
        Some(V::Error(e)) => Some(e.clone()),
        _ => None,
    };
    match wrapped.len() {
        0 => errors::new(&msg),
        1 => Error::new(WrapError {
            msg,
            err: err_at(wrapped[0]),
        }),
        _ => {
            if reordered {
                wrapped.sort();
            }
            let mut errs = Vec::new();
            for (k, &i) in wrapped.iter().enumerate() {
                if k > 0 && wrapped[k - 1] == i {
                    continue;
                }
                if let Some(e) = err_at(i) {
                    errs.push(e);
                }
            }
            Error::new(WrapErrors { msg, errs })
        }
    }
}
