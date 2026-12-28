//! The JVM runtime against JDK 25: every expected value comes from
//! `expected.rs`, which `JvmExpected.java` wrote with that JDK (run it
//! again after changing an input there). Each test lists every mismatch at
//! once.

#![allow(clippy::approx_constant, clippy::type_complexity)]

use super::runtime_jvm_tests as jvm;
use jvm::{JString, Throwable};

/// A Java value of the tables.
#[derive(Debug, Clone, Copy)]
pub enum A {
    /// `null`.
    N,
    B(bool),
    /// `byte`.
    Y(i8),
    /// `short`.
    H(i16),
    I(i32),
    L(i64),
    /// `char`.
    C(u16),
    /// `float`, by its bits.
    F(u32),
    /// `double`, by its bits.
    D(u64),
    S(&'static str),
    /// Another object: what its `toString()` and `hashCode()` give.
    O(&'static str, i32),
}

use A::*;

/// The Java member, its arguments, and what it gave: `=value`, or
/// `!class: message` for an exception.
type Row = (&'static str, &'static [A], &'static str);

include!("expected.rs");

/// A string of the tables: U+10D800 to U+10DFFF stand for the unpaired
/// surrogates, which a Rust string cannot hold.
fn js(text: &str) -> JString {
    let mut units = Vec::new();
    for c in text.chars() {
        let code = c as u32;
        if (0x10_D800..=0x10_DFFF).contains(&code) {
            units.push((code - 0x10_0000) as u16);
        } else {
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
    }
    JString::from_units(&units)
}

/// The way back from [`js`].
fn rs(s: &JString) -> String {
    char::decode_utf16(s.to_char_array())
        .map(|c| match c {
            Ok(c) => c,
            Err(e) => char::from_u32(0x10_0000 + u32::from(e.unpaired_surrogate())).unwrap(),
        })
        .collect()
}

/// What a string of the tables shows for a value.
trait Show {
    fn show(self) -> String;
}

macro_rules! show_display {
    ($($t:ty),*) => {$(
        impl Show for $t {
            fn show(self) -> String {
                self.to_string()
            }
        }
    )*};
}

show_display!(bool, i8, i16, i32, i64, &str, String);

impl Show for JString {
    fn show(self) -> String {
        rs(&self)
    }
}

impl<T: Show> Show for Option<T> {
    fn show(self) -> String {
        self.map_or("null".into(), Show::show)
    }
}

fn ok(value: impl Show) -> String {
    format!("={}", value.show())
}

fn res<T: Show>(result: Result<T, Throwable>) -> String {
    match result {
        Ok(value) => ok(value),
        Err(e) => format!("!{}", rs(&e.to_jstring())),
    }
}

#[derive(Default)]
struct Fails(Vec<String>);

impl Fails {
    fn check(&mut self, what: impl std::fmt::Debug, got: &str, want: &str) {
        if got != want {
            self.0
                .push(format!("{what:?}\n   got: {got:?}\n  want: {want:?}"));
        }
    }

    fn report(self) {
        assert!(
            self.0.is_empty(),
            "{} mismatches:\n{}",
            self.0.len(),
            self.0.join("\n")
        );
    }
}

/// SplitMix64, the same as `Rng` in `JvmExpected.java`.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// FNV-1a over the lines of a block, the same as `Digest` in
/// `JvmExpected.java`.
struct Digest(u64);

impl Digest {
    fn new() -> Digest {
        Digest(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, line: &str) {
        if std::env::var_os("JVM_TRACE").is_some() {
            println!("{line:?}");
        }
        for unit in line.encode_utf16().chain([0x0A]) {
            self.0 = (self.0 ^ u64::from(unit)).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn add_int(&mut self, n: i32) {
        if std::env::var_os("JVM_TRACE").is_some() {
            println!("{n}");
        }
        self.0 = (self.0 ^ n as i64 as u64).wrapping_mul(0x100_0000_01b3);
    }
}

// ------------------------------------------------------------ integers

/// `E0`, `Ei`, `El`, `Ea`: the exceptions of integer arithmetic, short.
fn brief<T: std::fmt::Display>(result: Result<T, Throwable>) -> String {
    match result {
        Ok(value) => value.to_string(),
        Err(e) => match e.to_jstring().to_string().as_str() {
            "java.lang.ArithmeticException: / by zero" => "E0".into(),
            "java.lang.ArithmeticException: integer overflow" => "Ei".into(),
            "java.lang.ArithmeticException: long overflow" => "El".into(),
            text if text.contains("Overflow to represent absolute value") => "Ea".into(),
            other => other.into(),
        },
    }
}

fn int_pair(a: i32, b: i32) -> String {
    use jvm::{integer, math};
    [
        brief(jvm::div(a, b)),
        brief(jvm::rem(a, b)),
        brief(math::floor_div(a, b)),
        brief(math::floor_mod(a, b)),
        brief(math::ceil_div(a, b)),
        brief(math::add_exact(a, b)),
        brief(math::subtract_exact(a, b)),
        brief(math::multiply_exact(a, b)),
        integer::compare(a, b).to_string(),
        integer::compare_unsigned(a, b).to_string(),
        brief(integer::divide_unsigned(a, b)),
        brief(integer::remainder_unsigned(a, b)),
        jvm::shl(a, b).to_string(),
        jvm::shr(a, b).to_string(),
        jvm::ushr(a, b).to_string(),
        integer::rotate_left(a, b).to_string(),
        integer::rotate_right(a, b).to_string(),
    ]
    .join(" ")
}

fn long_pair(a: i64, b: i64) -> String {
    use jvm::{long, math};
    [
        brief(jvm::div(a, b)),
        brief(jvm::rem(a, b)),
        brief(math::floor_div(a, b)),
        brief(math::floor_mod(a, b)),
        brief(math::ceil_div(a, b)),
        brief(math::add_exact(a, b)),
        brief(math::subtract_exact(a, b)),
        brief(math::multiply_exact(a, b)),
        long::compare(a, b).to_string(),
        long::compare_unsigned(a, b).to_string(),
        brief(long::divide_unsigned(a, b)),
        brief(long::remainder_unsigned(a, b)),
        jvm::shl(a, b).to_string(),
        jvm::shr(a, b).to_string(),
        jvm::ushr(a, b).to_string(),
        long::rotate_left(a, b as i32).to_string(),
        long::rotate_right(a, b as i32).to_string(),
    ]
    .join(" ")
}

fn int_single(a: i32) -> String {
    use jvm::{integer, math};
    [
        brief(math::negate_exact(a)),
        brief(math::increment_exact(a)),
        brief(math::decrement_exact(a)),
        brief(math::abs_exact(a)),
        math::abs(a).to_string(),
        integer::signum(a).to_string(),
        integer::bit_count(a).to_string(),
        integer::reverse(a).to_string(),
        integer::reverse_bytes(a).to_string(),
        integer::highest_one_bit(a).to_string(),
        integer::lowest_one_bit(a).to_string(),
        integer::number_of_leading_zeros(a).to_string(),
        integer::number_of_trailing_zeros(a).to_string(),
        (a as i8).to_string(),
        (a as i16).to_string(),
        (a as u16).to_string(),
    ]
    .join(" ")
}

fn long_single(a: i64) -> String {
    use jvm::{long, math};
    [
        brief(math::negate_exact(a)),
        brief(math::increment_exact(a)),
        brief(math::decrement_exact(a)),
        brief(math::abs_exact(a)),
        math::abs(a).to_string(),
        long::signum(a).to_string(),
        long::bit_count(a).to_string(),
        long::reverse(a).to_string(),
        long::reverse_bytes(a).to_string(),
        long::highest_one_bit(a).to_string(),
        long::lowest_one_bit(a).to_string(),
        long::number_of_leading_zeros(a).to_string(),
        long::number_of_trailing_zeros(a).to_string(),
        (a as i32).to_string(),
        brief(math::to_int_exact(a)),
    ]
    .join(" ")
}

fn casts(x: impl Into<f64> + Copy) -> String {
    format!(
        "{} {} {} {} {}",
        jvm::to_int(x),
        jvm::to_long(x),
        jvm::to_char(x),
        jvm::to_short(x),
        jvm::to_byte(x)
    )
}

#[test]
fn integers_match_the_jdk() {
    use jvm::{byte, integer, long, math, short};
    let mut fails = Fails::default();
    for (op, args, want) in INTEGERS {
        let text = |a: &A| match a {
            S(s) => Some(js(s)),
            _ => None,
        };
        let got = match (*op, *args) {
            ("Integer.parseInt", [s, I(r)]) => res(integer::parse_int_radix(text(s), *r)),
            ("Long.parseLong", [s, I(r)]) => res(long::parse_long_radix(text(s), *r)),
            ("Short.parseShort", [s, I(r)]) => res(short::parse_short_radix(text(s), *r)),
            ("Byte.parseByte", [s, I(r)]) => res(byte::parse_byte_radix(text(s), *r)),
            ("Integer.parseUnsignedInt", [s, I(r)]) => {
                res(integer::parse_unsigned_int_radix(text(s), *r))
            }
            ("Long.parseUnsignedLong", [s, I(r)]) => {
                res(long::parse_unsigned_long_radix(text(s), *r))
            }
            ("Integer.decode", [S(s)]) => res(integer::decode(js(s))),
            ("Long.decode", [S(s)]) => res(long::decode(js(s))),
            ("Integer.toString", [I(i), I(r)]) => ok(integer::to_string_radix(*i, *r)),
            ("Integer.toBinaryString", [I(i)]) => ok(integer::to_binary_string(*i)),
            ("Integer.toOctalString", [I(i)]) => ok(integer::to_octal_string(*i)),
            ("Integer.toHexString", [I(i)]) => ok(integer::to_hex_string(*i)),
            ("Integer.toUnsignedString", [I(i)]) => ok(integer::to_unsigned_string(*i)),
            ("Long.toString", [L(i), I(r)]) => ok(long::to_string_radix(*i, *r)),
            ("Long.toBinaryString", [L(i)]) => ok(long::to_binary_string(*i)),
            ("Long.toOctalString", [L(i)]) => ok(long::to_octal_string(*i)),
            ("Long.toHexString", [L(i)]) => ok(long::to_hex_string(*i)),
            ("Long.toUnsignedString", [L(i)]) => ok(long::to_unsigned_string(*i)),
            ("Math.absExact", [I(i)]) => res(math::abs_exact(*i)),
            ("Math.absExact", [L(i)]) => res(math::abs_exact(*i)),
            ("int", [I(a)]) => ok(int_single(*a)),
            ("int", [I(a), I(b)]) => ok(int_pair(*a, *b)),
            ("long", [L(a)]) => ok(long_single(*a)),
            ("long", [L(a), L(b)]) => ok(long_pair(*a, *b)),
            ("cast", [D(x)]) => ok(casts(f64::from_bits(*x))),
            ("cast", [F(x)]) => ok(casts(f32::from_bits(*x))),
            other => panic!("{other:?}"),
        };
        fails.check((op, args), &got, want);
    }
    // The forms without a radix.
    assert_eq!(res(integer::parse_int("-12")), "=-12");
    assert_eq!(res(long::parse_long("12")), "=12");
    assert_eq!(res(short::parse_short("12")), "=12");
    assert_eq!(res(byte::parse_byte("12")), "=12");
    fails.report();
}

/// Random pairs, as one digest: `int_pair` and the others say what differs
/// when the digest does (`JvmExpected.java` writes the same lines).
#[test]
fn random_integer_arithmetic_matches_the_jdk() {
    let (seed, count, ints, longs) = INT_SWEEP;
    let mut r = Rng(seed);
    let (mut i, mut l) = (Digest::new(), Digest::new());
    for _ in 0..count {
        let a = r.next() as i64 >> r.below(64);
        let b = r.next() as i64 >> r.below(64);
        i.add(&int_pair(a as i32, b as i32));
        i.add(&int_single(a as i32));
        l.add(&long_pair(a, b));
        l.add(&long_single(a));
    }
    assert_eq!((i.0, l.0), (ints, longs));
}

// ---------------------------------------------------------- characters

fn character(c: i32) -> [i32; 7] {
    use jvm::character as ch;
    let classes = [
        ch::is_letter(c),
        ch::is_digit(c),
        ch::is_letter_or_digit(c),
        ch::is_alphabetic(c),
        ch::is_upper_case(c),
        ch::is_lower_case(c),
        ch::is_whitespace(c),
        ch::is_space_char(c),
        ch::is_iso_control(c),
    ];
    let bits = (0..).zip(classes).map(|(i, is)| i32::from(is) << i).sum();
    [
        bits,
        ch::to_upper_case(c),
        ch::to_lower_case(c),
        ch::get_numeric_value(c),
        ch::digit(c, 10),
        ch::digit(c, 16),
        ch::digit(c, 36),
    ]
}

#[test]
fn characters_match_the_jdk() {
    use jvm::character as ch;
    let mut fails = Fails::default();
    for (c, want) in CHARACTERS {
        fails.check(c, &format!("{:?}", character(*c)), &format!("{want:?}"));
    }
    for (op, args, want) in CHARACTER_CALLS {
        let got = match (*op, *args) {
            ("Character.forDigit", [I(d), I(r)]) => ok(i32::from(ch::for_digit(*d, *r))),
            ("Character.toString", [I(c)]) => res(ch::to_string(*c)),
            ("Character.charCount", [I(c)]) => ok(ch::char_count(*c)),
            ("Character.isValidCodePoint", [I(c)]) => ok(ch::is_valid_code_point(*c)),
            ("Character.surrogate", [C(c)]) => ok(format!(
                "{} {} {} {} {}",
                ch::is_surrogate(*c),
                ch::is_high_surrogate(*c),
                ch::is_low_surrogate(*c),
                ch::is_surrogate_pair(*c, 0xDE00),
                ch::compare(*c, b'b'.into())
            )),
            ("Character.toCodePoint", [C(a), C(b)]) => ok(ch::to_code_point(*a, *b)),
            other => panic!("{other:?}"),
        };
        fails.check((op, args), &got, want);
    }
    // The overloads for `char`.
    assert_eq!(ch::to_upper_case(b'a' as u16), b'A' as u16);
    assert_eq!(ch::to_lower_case(b'A' as u16), b'a' as u16);
    assert!(ch::is_digit(b'7' as u16));
    fails.report();
    let mut d = Digest::new();
    for c in (0..0x3_3480).chain(0xE_0000..0xE_0200) {
        character(c).into_iter().for_each(|n| d.add_int(n));
    }
    assert_eq!(d.0, CHARACTER_SWEEP);
}
