//! The JVM runtime against JDK 25: every expected value comes from
//! `expected.rs`, which `JvmExpected.java` wrote with that JDK (run it
//! again after changing an input there). Each test lists every mismatch at
//! once.

#![allow(clippy::approx_constant, clippy::type_complexity)]

use super::runtime_jvm_tests as jvm;
use jvm::{Array, JString, Object, StringBuilder, Throwable, V};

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

/// A value of the tables as the runtime takes it.
fn value(a: &A) -> V {
    /// `Obj` of `JvmExpected.java`.
    #[derive(Clone)]
    struct Obj(JString, i32);

    impl Object for Obj {
        fn class_name(&self) -> &str {
            "JvmExpected$Obj"
        }

        fn equals(&self, other: &Obj) -> bool {
            self.0 == other.0
        }

        fn hash_code(&self) -> i32 {
            self.1
        }

        fn to_jstring(&self) -> JString {
            self.0.clone()
        }
    }

    match *a {
        N => V::Null,
        B(b) => jvm::v(&b),
        Y(i) => jvm::v(&i),
        H(i) => jvm::v(&i),
        I(i) => jvm::v(&i),
        L(i) => jvm::v(&i),
        C(c) => jvm::v(&c),
        F(x) => jvm::v(&f32::from_bits(x)),
        D(x) => jvm::v(&f64::from_bits(x)),
        S(s) => jvm::v(&js(s)),
        O(text, hash) => jvm::v(&Obj(js(text), hash)),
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
        for unit in js(line).to_char_array().into_iter().chain([0x0A]) {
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
            ("Integer.toUnsignedLong", [I(i)]) => ok(integer::to_unsigned_long(*i)),
            ("Float.intBitsToFloat", [I(i)]) => {
                ok(jvm::float::to_string(jvm::float::int_bits_to_float(*i)))
            }
            ("Double.longBitsToDouble", [L(i)]) => {
                ok(jvm::double::to_string(jvm::double::long_bits_to_double(*i)))
            }
            ("short", [H(i)]) => {
                let (unsigned, order) = (short::to_unsigned_int(*i), short::compare(*i, 7));
                ok(format!("{} {unsigned} {order}", short::to_string(*i)))
            }
            ("byte", [Y(i)]) => {
                let (unsigned, order) = (byte::to_unsigned_int(*i), byte::compare(*i, 7));
                ok(format!("{} {unsigned} {order}", byte::to_string(*i)))
            }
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
    assert_eq!(res(integer::parse_unsigned_int("4294967295")), "=-1");
    assert_eq!(
        res(long::parse_unsigned_long("18446744073709551615")),
        "=-1"
    );
    assert_eq!(
        (integer::to_string(-7), long::to_string(-8)),
        (js("-7"), js("-8"))
    );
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

// ---------------------------------------------------- double and float

const TENS: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// A random double of a shape, the same as in `JvmExpected.java`.
fn some_double(r: &mut Rng, shape: usize) -> f64 {
    let n = r.next();
    match shape {
        0 => f64::from_bits(n),
        1 => (n >> (11 + r.below(50))) as f64 / TENS[r.below(23) as usize],
        2 => (n as i64 >> r.below(64)) as f64,
        3 => f64::from_bits(n >> (12 + r.below(52))),
        4 => f64::from_bits(((r.below(2046) + 1) << 52) + r.below(5) - 2),
        _ => (n >> (11 + r.below(20))) as f64 / (1u64 << r.below(63)) as f64,
    }
}

fn some_float(r: &mut Rng, shape: usize) -> f32 {
    let n = r.next();
    match shape {
        0 => f32::from_bits(n as u32),
        1 => (n >> (40 + r.below(20))) as f32 / TENS[r.below(11) as usize] as f32,
        2 => (n as i64 >> r.below(64)) as f32,
        3 => f32::from_bits(n as u32 >> (9 + r.below(23))),
        4 => f32::from_bits(((r.below(254) as u32 + 1) << 23) + r.below(5) as u32 - 2),
        _ => (n >> (40 + r.below(20))) as f32 / (1u64 << r.below(63)) as f32,
    }
}

fn some_number(r: &mut Rng) -> String {
    let mut b = String::from(if r.below(4) == 0 { "-" } else { "" });
    let (digits, point) = (1 + r.below(25), r.below(26));
    for i in 0..digits {
        if i == point {
            b.push('.');
        }
        b.push(char::from(b'0' + r.below(10) as u8));
    }
    if r.below(2) == 0 {
        b.push(if r.below(2) == 0 { 'e' } else { 'E' });
        b.push_str(&(r.below(700) as i64 - 350).to_string());
    }
    b
}

fn double_roundings(x: f64) -> String {
    use jvm::{double, math};
    let d = |x: f64| double::to_string(x).to_string();
    [
        math::round(x).to_string(),
        d(math::rint(x)),
        d(math::floor(x)),
        d(math::ceil(x)),
        d(math::abs(x)),
        d(math::signum(x)),
        d(math::sqrt(x)),
        jvm::float::to_string(x as f32).to_string(),
        d(math::to_radians(x)),
        d(math::to_degrees(x)),
        format!("{:x}", double::double_to_long_bits(x)),
        double::is_nan(x).to_string(),
        double::is_infinite(x).to_string(),
        double::is_finite(x).to_string(),
    ]
    .join(" ")
}

fn float_roundings(x: f32) -> String {
    use jvm::{float, math};
    [
        math::round_float(x).to_string(),
        float::to_string(math::abs(x)).to_string(),
        float::to_string(math::signum(x)).to_string(),
        jvm::double::to_string(x.into()).to_string(),
        format!("{:x}", float::float_to_int_bits(x)),
        float::is_nan(x).to_string(),
        float::is_infinite(x).to_string(),
        float::is_finite(x).to_string(),
    ]
    .join(" ")
}

fn double_pair(a: f64, b: f64) -> String {
    use jvm::{double, math};
    let d = |x: f64| double::to_string(x).to_string();
    [
        d(a % b),
        d(a / b),
        d(math::max(a, b)),
        d(math::min(a, b)),
        double::compare(a, b).to_string(),
        double::equals(a, b).to_string(),
    ]
    .join(" ")
}

fn float_pair(a: f32, b: f32) -> String {
    use jvm::{float, math};
    let f = |x: f32| float::to_string(x).to_string();
    [
        f(a % b),
        f(a / b),
        f(math::max(a, b)),
        f(math::min(a, b)),
        float::compare(a, b).to_string(),
        float::equals(a, b).to_string(),
    ]
    .join(" ")
}

#[test]
fn doubles_match_the_jdk() {
    use jvm::{double, float};
    let mut fails = Fails::default();
    let (d, f) = (f64::from_bits, f32::from_bits);
    for (op, args, want) in DOUBLES {
        let got = match (*op, *args) {
            ("Double.toString", [D(x)]) => ok(double::to_string(d(*x))),
            ("Float.toString", [F(x)]) => ok(float::to_string(f(*x))),
            ("double", [D(x)]) => ok(double_roundings(d(*x))),
            ("float", [F(x)]) => ok(float_roundings(f(*x))),
            ("double", [D(a), D(b)]) => ok(double_pair(d(*a), d(*b))),
            ("float", [F(a), F(b)]) => ok(float_pair(f(*a), f(*b))),
            ("Double.parseDouble", [S(s)]) => {
                res(double::parse_double(js(s)).map(|x| format!("{:x}", x.to_bits())))
            }
            ("Float.parseFloat", [S(s)]) => {
                res(float::parse_float(js(s)).map(|x| format!("{:x}", x.to_bits())))
            }
            other => panic!("{other:?}"),
        };
        fails.check((op, args), &got, want);
    }
    for (op, args, want) in POWERS {
        let [D(a), D(b)] = *args else {
            panic!("{args:?}")
        };
        let got = ok(double::to_string(jvm::math::pow(d(*a), d(*b))));
        fails.check((op, d(*a), d(*b)), &got, want);
    }
    fails.report();
}

/// Random numbers of every shape, as digests.
#[test]
fn random_doubles_match_the_jdk() {
    let (seed, count, shapes) = DOUBLE_SWEEP;
    let mut r = Rng(seed);
    // The table's own random rows came first.
    for shape in 0..shapes.len() {
        for _ in 0..50 {
            some_double(&mut r, shape);
            some_float(&mut r, shape);
        }
    }
    for i in 0..40 {
        some_double(&mut r, if i % 2 == 0 { 1 } else { 5 });
    }
    let mut fails = Fails::default();
    for (shape, want) in shapes {
        let mut d = [(); 4].map(|()| Digest::new());
        for _ in 0..count {
            let x = some_double(&mut r, *shape);
            let other = r.below(6) as usize;
            let y = some_double(&mut r, other);
            let u = some_float(&mut r, *shape);
            let other = r.below(6) as usize;
            let v = some_float(&mut r, other);
            d[0].add(&jvm::double::to_string(x).to_string());
            d[1].add(&jvm::float::to_string(u).to_string());
            d[2].add(&double_roundings(x));
            d[2].add(&float_roundings(u));
            d[3].add(&double_pair(x, y));
            d[3].add(&float_pair(u, v));
        }
        let got = d.map(|d| d.0);
        fails.check(
            ("shape", shape),
            &format!("{got:x?}"),
            &format!("{want:x?}"),
        );
    }
    let (count, want) = PARSE_SWEEP;
    let mut d = Digest::new();
    for _ in 0..count {
        let s = some_number(&mut r);
        let x = jvm::double::parse_double(&*s).unwrap().to_bits();
        let y = jvm::float::parse_float(&*s).unwrap().to_bits();
        d.add(&format!("{s} {x:x} {y:x}"));
    }
    fails.check("parse", &format!("{:x}", d.0), &format!("{want:x}"));
    let (count, want) = SQUARE_SWEEP;
    let (mut r, mut d) = (Rng(seed), Digest::new());
    for _ in 0..count {
        let shape = r.below(6) as usize;
        let square = jvm::math::pow(some_double(&mut r, shape), 2.0);
        d.add(&format!("{:x}", jvm::double::double_to_long_bits(square)));
    }
    fails.check("squares", &format!("{:x}", d.0), &format!("{want:x}"));
    fails.report();
}

// ------------------------------------------------------- String.format

#[test]
fn formats_match_the_jdk() {
    let mut fails = Fails::default();
    for (op, args, want) in FORMATS.iter().chain(RANDOM_FORMATS) {
        let [S(format), args @ ..] = args else {
            panic!("{args:?}")
        };
        let values: Vec<V> = args.iter().map(value).collect();
        let got = match *op {
            "format" => res(jvm::format::format(js(format), &values)),
            "long format" => {
                let text = jvm::format::format(js(format), &values);
                res(text.map(|s| format!("{} {}", s.length(), s.hash_code())))
            }
            "printf" => {
                let mut text = String::from("=");
                let print = &mut |piece: &JString| text.push_str(&piece.to_string());
                let end = jvm::format::format_to(print, js(format), &values);
                match end {
                    Ok(()) => text,
                    Err(e) => format!("{text}!{e}"),
                }
            }
            other => panic!("{other}"),
        };
        fails.check((op, format, args), &got, want);
    }
    // The macro takes Rust values.
    let name = JString::new("pen");
    let text = jvm::format!(
        "%-4s|%3d|%.1f|%b|%c|%s",
        name,
        7,
        2.25,
        true,
        b'x' as u16,
        "s"
    );
    fails.check("format!", &res(text), "=pen |  7|2.3|true|x|s");
    fails.report();
}

// ------------------------------------------------------------- strings

impl Show for Array<JString> {
    fn show(self) -> String {
        let parts: String = (&self)
            .into_iter()
            .map(|s| format!("[{}]", rs(&s)))
            .collect();
        format!("{}{parts}", self.length())
    }
}

fn about(s: &JString) -> String {
    let reversed = StringBuilder::from_text(s);
    reversed.reverse();
    let parts = [
        s.length().to_string(),
        s.is_empty().to_string(),
        s.is_blank().to_string(),
        s.hash_code().to_string(),
        rs(&s.trim()),
        rs(&s.strip()),
        rs(&s.strip_leading()),
        rs(&s.strip_trailing()),
        rs(&s.to_upper_case()),
        rs(&s.to_lower_case()),
        rs(&reversed.to_jstring()),
        s.code_points().len().to_string(),
        rs(&s.repeat(2).unwrap()),
    ];
    parts.join("|")
}

fn string_pair(a: &JString, b: &JString) -> String {
    [
        a.compare_to(b).to_string(),
        a.compare_to_ignore_case(b).to_string(),
        a.equals(b).to_string(),
        a.equals_ignore_case(b).to_string(),
        a.index_of(b).to_string(),
        a.last_index_of(b).to_string(),
        a.contains(b).to_string(),
        a.starts_with(b).to_string(),
        a.ends_with(b).to_string(),
        a.starts_with_at(b, 1).to_string(),
        a.index_of_from(b, 1).to_string(),
        a.last_index_of_from(b, 1).to_string(),
        rs(&a.concat(b)),
        rs(&a.replace(b, "<>")),
    ]
    .join(" ")
}

const UNITS: [u16; 12] = [
    0x61, 0x62, 0x41, 0x42, 0x20, 0x2C, 0x2E, 0xE9, 0xDF, 0xAC00, 0xD83D, 0xDE00,
];

fn some_text(r: &mut Rng, most: u64) -> JString {
    let count = r.below(most);
    let units: Vec<u16> = (0..count).map(|_| UNITS[r.below(12) as usize]).collect();
    JString::from_units(&units)
}

#[test]
fn strings_match_the_jdk() {
    let mut fails = Fails::default();
    for (op, args, want) in STRING_ROWS {
        let got = match (*op, *args) {
            ("about", [S(s)]) => ok(about(&js(s))),
            ("charAt", [S(s), I(i)]) => res(js(s).char_at(*i).map(i32::from)),
            ("codePointAt", [S(s), I(i)]) => res(js(s).code_point_at(*i)),
            ("substring", [S(s), I(i)]) => res(js(s).substring_from(*i)),
            ("substring" | "subSequence", [S(s), I(a), I(b)]) => res(js(s).substring(*a, *b)),
            ("toLowerCase", [S(s)]) => ok(js(s).to_lower_case()),
            ("pair", [S(a), S(b)]) => ok(string_pair(&js(a), &js(b))),
            ("indexOf", [S(a), S(b), I(i)]) => ok(js(a).index_of_from(js(b), *i)),
            ("indexOf", [S(a), C(b), I(i)]) => ok(js(a).index_of_from(*b, *i)),
            ("indexOf", [S(a), I(b), I(i)]) => ok(js(a).index_of_from(*b, *i)),
            ("indexOf", [S(a), I(b)]) => ok(js(a).index_of(*b)),
            ("lastIndexOf", [S(a), S(b), I(i)]) => ok(js(a).last_index_of_from(js(b), *i)),
            ("lastIndexOf", [S(a), C(b), I(i)]) => ok(js(a).last_index_of_from(*b, *i)),
            ("lastIndexOf", [S(a), I(b)]) => ok(js(a).last_index_of(*b)),
            ("startsWith", [S(a), S(b), I(i)]) => ok(js(a).starts_with_at(js(b), *i)),
            ("repeat", [S(s), I(n)]) => res(js(s).repeat(*n)),
            ("replace", [S(s), C(a), C(b)]) => ok(js(s).replace(*a, *b)),
            ("replace", [S(s), S(a), S(b)]) => ok(js(s).replace(js(a), js(b))),
            ("split", [S(s), S(by)]) => ok(js(s).split(js(by))),
            ("split", [S(s), S(by), I(n)]) => ok(js(s).split_limit(js(by), *n)),
            ("join", [S(by), parts @ ..]) => {
                let parts: Vec<Option<JString>> = parts
                    .iter()
                    .map(|p| match p {
                        S(s) => Some(js(s)),
                        _ => None,
                    })
                    .collect();
                ok(JString::join(js(by), &parts))
            }
            ("lines", [S(s)]) => ok(Array::from(js(s).lines())),
            other => panic!("{other:?}"),
        };
        fails.check((op, args), &got, want);
    }
    let joined = jvm::concat!("n=", 1, b'c' as u16, None::<i32>, 1.0, js("\u{1F600}"));
    fails.check("concat!", &rs(&joined), "n=1cnull1.0\u{1F600}");
    // Rust text and the order and equality of a map key.
    let s = JString::new("b");
    assert!(s == "b" && s > JString::new("a") && s.equals("b") && !s.equals(None::<JString>));
    // U+FFFF is one unit, the emoji's first one is smaller.
    assert!(js("\u{1F600}") < js("\u{FFFF}"));
    fails.report();
    let (count, want) = STRING_SWEEP;
    let (mut r, mut d) = (Rng(INT_SWEEP.0), Digest::new());
    for _ in 0..count {
        let (a, b, c) = (
            some_text(&mut r, 9),
            some_text(&mut r, 4),
            some_text(&mut r, 3),
        );
        d.add(&about(&a));
        d.add(&string_pair(&a, &b));
        d.add(&string_pair(&a, &a.to_upper_case()));
        d.add(&rs(&a.replace(&b, &c)));
        let splits = [a.split(","), a.split_limit("", 3), a.split_limit(" ", -1)];
        d.add(&splits.map(Show::show).concat());
    }
    assert_eq!(d.0, want);
}

/// One random change of a builder, the same as in `JvmExpected.java`.
fn change(r: &mut Rng, b: &StringBuilder) -> String {
    let op = r.below(10);
    let x = r.below(b.length() as u64 + 2) as i32;
    let y = x + r.below(4) as i32 - if r.below(9) == 0 { 2 } else { 0 };
    let s = some_text(r, 4);
    let done = match op {
        0..=2 => Ok(b.append(&s)),
        3 => b.insert(x, &s),
        4 => Ok(b.reverse()),
        5 => b.delete_char_at(x),
        6 => b.delete(x, y),
        7 => b.replace(x, y, &s),
        8 => b.set_length(y),
        _ => {
            let (first, last) = (b.index_of(&s), b.last_index_of(&s));
            return format!("={first} {last} {} {}", b.length(), rs(&b.to_jstring()));
        }
    };
    let got = res(done.map(|b| b.to_jstring()));
    format!("{got} {}", rs(&b.to_jstring()))
}

#[test]
fn builders_match_the_jdk() {
    let mut fails = Fails::default();
    for (op, args, want) in BUILDER_ROWS {
        let b = StringBuilder::new();
        if let [S(s), ..] = args {
            b.append(&js(s));
        }
        let text = |b: Result<&StringBuilder, Throwable>| res(b.map(|b| b.to_jstring()));
        let got = match (*op, *args) {
            ("append", [x]) => {
                let b = StringBuilder::from_text("<");
                b.append(&value(x)).append(">");
                ok(b.to_jstring())
            }
            ("charAt", [_, I(i)]) => res(b.char_at(*i).map(i32::from)),
            ("setCharAt", [_, I(i)]) => text(b.set_char_at(*i, b'X'.into())),
            ("deleteCharAt", [_, I(i)]) => text(b.delete_char_at(*i)),
            ("setLength", [_, I(i)]) => text(b.set_length(*i)),
            ("insert", [_, I(i)]) => text(b.insert(*i, "XY")),
            ("substring", [_, I(i)]) => res(b.substring_from(*i)),
            ("substring", [_, I(i), I(k)]) => res(b.substring(*i, *k)),
            ("delete", [_, I(i), I(k)]) => text(b.delete(*i, *k)),
            ("replace", [_, I(i), I(k)]) => text(b.replace(*i, *k, "XYZ")),
            ("appendCodePoint", [I(x), I(y)]) => text(
                b.append_code_point(*x)
                    .and_then(|b| b.append_code_point(*y)),
            ),
            other => panic!("{other:?}"),
        };
        fails.check((op, args), &got, want);
    }
    fails.report();
    let (count, want) = BUILDER_SWEEP;
    // The strings of the other sweep came first.
    let (mut r, mut d) = (Rng(INT_SWEEP.0), Digest::new());
    for _ in 0..STRING_SWEEP.0 {
        for most in [9, 4, 3] {
            some_text(&mut r, most);
        }
    }
    for _ in 0..count {
        let b = StringBuilder::from_text(some_text(&mut r, 6));
        for _ in 0..10 {
            d.add(&change(&mut r, &b));
        }
    }
    assert_eq!(d.0, want);
}

// ---------------------------------------------------- hash codes, maps

use jvm::{Cursor, RawHashMap, RawLinkedHashMap, Walk};

/// A key whose hash code is chosen, as `Slot` in `JvmExpected.java`.
#[derive(Clone)]
struct Slot {
    id: i32,
    hash: i32,
}

impl Object for Slot {
    fn class_name(&self) -> &str {
        "JvmExpected$Slot"
    }

    fn to_jstring(&self) -> JString {
        format!("Slot[id={}, hash={}]", self.id, self.hash).into()
    }

    fn hash_code(&self) -> i32 {
        self.hash
    }

    fn equals(&self, other: &Slot) -> bool {
        self.id == other.id && self.hash == other.hash
    }

    fn compare_to(&self, other: &Slot) -> Option<i32> {
        self.id.compare_to(&other.id)
    }
}

/// `List.of(a, b)` as a key.
#[derive(Clone)]
struct Two(i32, i32);

impl Object for Two {
    fn class_name(&self) -> &str {
        "Two"
    }

    fn equals(&self, other: &Two) -> bool {
        self.0 == other.0 && self.1 == other.1
    }

    fn hash_code(&self) -> i32 {
        jvm::hash!(self.0, self.1)
    }

    fn to_jstring(&self) -> JString {
        format!("[{}, {}]", self.0, self.1).into()
    }
}

type Map<K> = RawHashMap<K, i32>;

/// The values in the order of the map, and -1.
fn order<K: Object>(m: &Map<K>, d: &mut Digest) {
    for (_, v) in m.iter() {
        d.add_int(*v);
    }
    d.add_int(-1);
}

fn put_all<K: Object>(m: &mut Map<K>, from: &Map<K>) {
    m.reserve(from.size());
    for (k, v) in from.iter() {
        m.put(k.clone(), *v);
    }
}

fn copy<K: Object>(from: &Map<K>) -> Map<K> {
    let mut m = RawHashMap::new();
    put_all(&mut m, from);
    m
}

/// `compute` and the others with a function that gives the value a new key
/// gets.
fn compute<K: Object>(m: &mut Map<K>, key: K, value: i32) -> bool {
    if m.find_to_compute(&key).is_some() {
        return false;
    }
    m.add_computed(key, value);
    true
}

fn remove_if<M: Walk>(m: &mut M, mut remove: impl FnMut(&M, jvm::RawEntry) -> bool) {
    let mut cursor = Cursor::new(m);
    while cursor.has_next() {
        let at = cursor.next(m).unwrap();
        if remove(m, at) {
            cursor.remove(m).unwrap();
        }
    }
}

/// One random map, the same as in `JvmExpected.java`.
fn map_run<K: Object>(r: &mut Rng, key: impl Fn(i32) -> K, d: &mut Digest) {
    fn pick<T: Copy>(r: &mut Rng, of: &[T]) -> T {
        of[r.below(of.len() as u64) as usize]
    }
    let range: u64 = pick(r, &[10, 24, 90, 400]);
    let mut m: Map<K> = match r.below(4) {
        0 => RawHashMap::with_capacity(pick(r, &[0, 1, 2, 3, 12, 16, 17, 64, 100])).unwrap(),
        1 => {
            let capacity = pick(r, &[0, 1, 5, 33]);
            RawHashMap::with_load_factor(capacity, pick(r, &[0.5, 0.7, 0.75, 1.0, 3.0])).unwrap()
        }
        _ => RawHashMap::new(),
    };
    let steps = 20 + r.below(120);
    let adding = 3 + r.below(9);
    for _ in 0..steps {
        let op = r.below(20);
        let i = r.below(range) as i32;
        match op {
            op if op < adding => {
                for _ in 0..=r.below(12) {
                    let at = r.below(range) as i32;
                    m.put(key(at), at);
                }
            }
            3..=5 => {
                m.remove(&key(i));
            }
            6..=8 => {
                for _ in 0..=r.below(12) {
                    m.remove(&key(r.below(range) as i32));
                }
            }
            9 | 10 => {
                compute(&mut m, key(i), i);
            }
            11 => {
                if !compute(&mut m, key(i), i) {
                    m.remove(&key(i));
                }
            }
            12 => {
                for _ in 0..=r.below(12) {
                    let at = r.below(range) as i32;
                    compute(&mut m, key(at), at);
                }
            }
            13 => {
                m.put(key(i), i);
            }
            14 => {
                let by = 2 + r.below(5) as i32;
                remove_if(&mut m, |m, at| m.value(at) % by == 0);
            }
            15 => {
                let mut other = RawHashMap::new();
                for _ in 0..r.below(30) {
                    let at = r.below(range) as i32;
                    other.put(key(at), at);
                }
                put_all(&mut m, &other);
            }
            16 => {
                let copy = copy(&m);
                order(&copy, d);
                if i % 2 == 0 {
                    m.clear();
                    put_all(&mut m, &copy);
                }
            }
            17 => order(&m.clone(), d),
            18 => {
                let mut set = RawHashMap::for_elements(m.size());
                for (k, v) in m.iter() {
                    set.put(k.clone(), *v);
                }
                order_of_set(&set, d);
                let mut some = Vec::new();
                for _ in 0..r.below(20) {
                    some.push(key(r.below(range) as i32));
                }
                if set.size() as usize > some.len() {
                    for k in &some {
                        set.remove(k);
                    }
                } else {
                    remove_if(&mut set, |set, at| {
                        some.iter().any(|k| k.equals(set.key(at)))
                    });
                }
                order_of_set(&set, d);
            }
            _ => {
                if i % 4 == 0 {
                    m.clear();
                }
            }
        }
        order(&m, d);
    }
    d.add_int(m.size());
    let sum = |hashes: &mut dyn Iterator<Item = i32>| hashes.fold(0, i32::wrapping_add);
    d.add_int(sum(&mut m.iter().map(|(k, _)| k.hash_code())));
    let entry = |(k, v): (&K, &i32)| jvm::hash::of_entry(k.hash_code(), *v);
    d.add_int(sum(&mut m.iter().map(entry)));
}

fn order_of_set<K: Object>(set: &Map<K>, d: &mut Digest) {
    for (_, v) in set.iter() {
        d.add_int(*v);
    }
}

#[test]
fn random_maps_match_the_jdk() {
    let (seed, runs, want) = MAP_SWEEP;
    let mut r = Rng(seed);
    let same_hash = |i: i32| {
        let pairs: String = (0..9)
            .map(|bit| if i >> bit & 1 == 0 { "Aa" } else { "BB" })
            .collect();
        JString::from(pairs)
    };
    let long = |i: i32| (i64::from(i) << 32) ^ i64::from(i);
    let mut got = Vec::new();
    for family in 0..want.len() {
        let mut d = Digest::new();
        for _ in 0..runs {
            match family {
                0 => map_run(&mut r, |i| i, &mut d),
                1 => map_run(&mut r, |i| i * 16, &mut d),
                2 => map_run(&mut r, |i| i * 1024 - 5000, &mut d),
                3 => map_run(&mut r, |i| i * 0x10001, &mut d),
                4 => map_run(&mut r, |i| jvm::concat!("key", i), &mut d),
                5 => map_run(&mut r, same_hash, &mut d),
                6 => map_run(&mut r, long, &mut d),
                7 => map_run(&mut r, |i| (i != 0).then(|| long(i)), &mut d),
                8 => map_run(&mut r, |i| f64::from(i) * 0.5, &mut d),
                9 => map_run(&mut r, |i| (i * 7) as u16, &mut d),
                10 => {
                    let slot = |i| Slot {
                        id: i * 37 % 1009,
                        hash: i % 5 * 64,
                    };
                    map_run(&mut r, slot, &mut d)
                }
                11 => {
                    let slot = |i| Slot {
                        id: i,
                        hash: ((i % 3) << 16) | (i % 2),
                    };
                    map_run(&mut r, slot, &mut d)
                }
                _ => map_run(&mut r, |i| Two(i / 10, i % 10), &mut d),
            }
        }
        got.push(d.0);
    }
    let same: Vec<bool> = got.iter().zip(want).map(|(a, b)| a == b).collect();
    assert_eq!(got, want, "by family: {same:?}");
    let (runs, want) = LINKED_SWEEP;
    let mut d = Digest::new();
    for _ in 0..runs {
        linked_run(&mut r, &mut d);
    }
    assert_eq!(d.0, want);
}

/// One random `LinkedHashMap`, the same as in `JvmExpected.java`.
fn linked_run(r: &mut Rng, d: &mut Digest) {
    let mut m = match r.below(2) {
        0 => RawLinkedHashMap::by_access(4, 0.75).unwrap(),
        _ => RawLinkedHashMap::new(),
    };
    let range = [4, 12, 60][r.below(3) as usize];
    for step in 0..60 {
        let (op, i) = (r.below(16), r.below(range));
        let k = JString::from(format!("k{i}"));
        // A use of the entry, and its value.
        let used = |m: &mut RawLinkedHashMap<JString, i32>| {
            let at = m.find(&k)?;
            m.touch(at);
            Some(at)
        };
        let got = match op {
            5 | 6 => m.get(&k).copied().show(),
            7 => m.get(&k).map_or(-1, |v| *v).show(),
            8 => m.contains_key(&k).show(),
            9 => m.remove(&k).map(|(_, v)| v).show(),
            10 | 11 => match used(&mut m) {
                Some(at) => m.value(at).show(),
                None => {
                    m.add(k.clone(), step);
                    if op == 10 { "null".into() } else { step.show() }
                }
            },
            12 => {
                let at = match used(&mut m) {
                    Some(at) => {
                        *m.value_mut(at) += 1;
                        at
                    }
                    None => m.add(k.clone(), 1),
                };
                m.value(at).show()
            }
            13 => {
                remove_if(&mut m, |m, at| m.value(at) % 3 == 0);
                String::new()
            }
            14 => {
                m = m.clone();
                String::new()
            }
            15 if i == 0 => {
                m.clear();
                assert!(m.is_empty());
                String::new()
            }
            15 => m
                .last()
                .map(|at| format!("{}={}", rs(m.key(at)), m.value(at)))
                .show(),
            _ => m.put(k.clone(), step).show(),
        };
        d.add(&format!("{got} {} {}", m.size(), map_text(m.iter())));
    }
}

/// `{a=1, b=2}`.
fn map_text<'a>(entries: impl Iterator<Item = (&'a JString, &'a i32)>) -> String {
    let entries: Vec<String> = entries.map(|(k, v)| format!("{}={v}", rs(k))).collect();
    format!("{{{}}}", entries.join(", "))
}

fn iterators() -> Result<String, Throwable> {
    let mut m: Map<i32> = RawHashMap::new();
    for i in 0..4 {
        m.put(i, i);
    }
    let mut out = String::new();
    let mut it = Cursor::new(&m);
    out += &m.key(it.next(&m)?).to_string();
    out += &m.key(it.next(&m)?).to_string();
    m.put(9, 9);
    out += &it.has_next().to_string();
    out += &res(it.next(&m).map(|at| *m.key(at)));
    out += &res(it.remove(&mut m).map(|()| "removed"));
    let mut second = Cursor::new(&m);
    out += &res(second.remove(&mut m).map(|()| "removed"));
    out += &m.key(second.next(&m)?).to_string();
    second.remove(&mut m)?;
    out += &res(second.remove(&mut m).map(|()| "removed"));
    while second.has_next() {
        out += &m.key(second.next(&m)?).to_string();
    }
    out += &res(second.next(&m).map(|at| *m.key(at)));
    let mut walk = Cursor::new(&m);
    while walk.has_next() {
        let k = *m.key(walk.next(&m)?);
        if k == 9 {
            m.remove(&k);
        }
    }
    let text = |m: &Map<i32>| {
        let entries: Vec<String> = m.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!("{{{}}}", entries.join(", "))
    };
    out += &text(&m);
    let mut remove_all = || {
        let mut walk = Cursor::new(&m);
        while walk.has_next() {
            let k = *m.key(walk.next(&m)?);
            m.remove(&k);
        }
        Ok("done")
    };
    out += &res(remove_all());
    Ok(out + &text(&m))
}

#[test]
fn hashes_match_the_jdk() {
    use jvm::hash;
    let mut fails = Fails::default();
    for (op, args, want) in HASHES {
        let values: Vec<V> = args.iter().map(value).collect();
        let hashes = values.iter().map(Object::hash_code);
        let words = || {
            args.iter().map(|a| match a {
                S(s) => js(s),
                other => panic!("{other:?}"),
            })
        };
        let by_access = || {
            let mut m = RawLinkedHashMap::by_access(16, 0.75).unwrap();
            for w in words() {
                let length = w.length();
                m.put(w, length);
            }
            m
        };
        let got = match *op {
            "Objects.hashCode" => ok(values[0].hash_code()),
            "Objects.hash" => ok(hash::of_values(&values)),
            "List.hashCode" => ok(hash::of_items(hashes)),
            "record" => ok(hash::of_record(hashes)),
            "HashSet" => {
                let mut set = RawHashMap::for_elements(args.len() as i32);
                for w in words() {
                    set.put(w, ());
                }
                let set: Vec<JString> = set.iter().map(|(k, ())| k.clone()).collect();
                ok(Array::from(set))
            }
            "HashMap" => {
                let mut m = RawHashMap::new();
                for w in words() {
                    match m.find_to_compute(&w) {
                        Some(at) => *m.value_mut(at) += 1,
                        None => {
                            m.add_computed(w, 1);
                        }
                    }
                }
                ok(map_text(m.iter()))
            }
            "LinkedHashMap" => {
                let mut m = RawLinkedHashMap::new();
                for w in words() {
                    match m.find(&w) {
                        Some(at) => *m.value_mut(at) += 1,
                        None => {
                            m.add(w, 1);
                        }
                    }
                }
                m.remove(&js("fox"));
                m.put(js("fox"), 9);
                m.put(js("quick"), 8);
                ok(map_text(m.clone().iter()))
            }
            "LinkedHashMap access order" => {
                let mut m = by_access();
                m.get(&js("quick"));
                m.contains_key(&js("brown"));
                m.get(&js("lazy"));
                m.put(js("fox"), 9);
                m.get(&js("none"));
                ok(map_text(m.clone().iter()))
            }
            "LinkedHashMap access order, get while walking" => {
                let mut m = by_access();
                let mut walk = |all: bool| -> Result<&str, Throwable> {
                    let mut it = Cursor::new(&m);
                    while it.has_next() {
                        let w = m.key(it.next(&m)?).clone();
                        if all || w == "jugs" {
                            m.get(&w);
                        }
                    }
                    Ok("no exception")
                };
                walk(false).unwrap();
                res(walk(true))
            }
            "HashMap(-1)" => res(Map::<i32>::with_capacity(-1).map(|_| "")),
            "HashMap(1, 0)" => res(Map::<i32>::with_load_factor(1, 0.0).map(|_| "")),
            "HashMap(1, NaN)" => res(Map::<i32>::with_load_factor(1, f32::NAN).map(|_| "")),
            "iterator" => res(iterators()),
            other => panic!("{other}"),
        };
        fails.check((op, args), &got, want);
    }
    fails.report();
}

/// Keys with one hash code and no order: the JDK's order goes by addresses.
#[derive(Clone)]
struct Unordered(i32, i32);

impl Object for Unordered {
    fn class_name(&self) -> &str {
        "Unordered"
    }

    fn to_jstring(&self) -> JString {
        jvm::identity_text(self.class_name())
    }

    fn hash_code(&self) -> i32 {
        self.1
    }

    fn equals(&self, other: &Unordered) -> bool {
        self.0 == other.0
    }
}

#[test]
fn an_order_that_changes_from_run_to_run_stops() {
    let stops = |m: &Map<Unordered>| {
        let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.first()));
        first.is_err()
    };
    let mut m = RawHashMap::with_capacity(64).unwrap();
    for i in 0..8 {
        m.put(Unordered(i, 5), i);
    }
    // A list keeps the order in which they came.
    assert!(m.iter().map(|(_, v)| *v).eq(0..8));
    for i in 8..200 {
        m.put(Unordered(i, 5), i);
        assert!(stops(&m));
    }
    assert_eq!(m.size(), 200);
    for i in 0..200 {
        assert_eq!(m.get(&Unordered(i, 5)), Some(&i));
    }
    for i in 0..199 {
        assert!(m.remove(&Unordered(i, 5)).is_some_and(|(_, v)| v == i));
        assert!(!m.contains_key(&Unordered(i, 5)));
    }
    // With one entry there is one order.
    assert_eq!(m.iter().count(), 1);
    m.clear();
    m.put(Unordered(1, 1), 1);
    m.put(Unordered(2, 2), 2);
    assert!(!stops(&m));
}

// -------------------------------------------------------------- Random

use jvm::Random;

fn random(r: &Random, op: &str, a: i64, b: i64) -> Result<String, Throwable> {
    let (x, y) = (a as f64 / 8.0, b as f64 / 8.0);
    Ok(match op {
        "nextInt()" => jvm::string_of(&r.next_int()),
        "nextInt(b)" => jvm::string_of(&r.next_int_below(b as i32)?),
        "nextInt(a, b)" => jvm::string_of(&r.next_int_in(a as i32, b as i32)?),
        "nextLong()" => jvm::string_of(&r.next_long()),
        "nextLong(b)" => jvm::string_of(&r.next_long_below(b)?),
        "nextLong(a, b)" => jvm::string_of(&r.next_long_in(a, b)?),
        "nextDouble()" => jvm::string_of(&r.next_double()),
        "nextDouble(b)" => jvm::string_of(&r.next_double_below(y)?),
        "nextDouble(a, b)" => jvm::string_of(&r.next_double_in(x, y)?),
        "nextFloat()" => jvm::string_of(&r.next_float()),
        "nextBoolean()" => jvm::string_of(&r.next_boolean()),
        "nextGaussian()" => jvm::string_of(&r.next_gaussian()),
        other => panic!("{other}"),
    }
    .to_string())
}

fn shuffled(r: &Random, n: i32) -> String {
    let list = jvm::ArrayList::from(&jvm::arrays::as_list(&(0..n).collect()));
    jvm::collections::shuffle(&list, r);
    list.to_jstring().to_string()
}

const RANDOM_OPS: [&str; 12] = [
    "nextInt()",
    "nextInt(b)",
    "nextInt(a, b)",
    "nextLong()",
    "nextLong(b)",
    "nextLong(a, b)",
    "nextDouble()",
    "nextDouble(b)",
    "nextDouble(a, b)",
    "nextFloat()",
    "nextBoolean()",
    "nextGaussian()",
];

#[test]
fn random_matches_the_jdk() {
    let mut fails = Fails::default();
    for (op, args, want) in RANDOM_ROWS {
        let got = match *args {
            [L(seed), L(a), L(b)] => {
                let r = Random::new(*seed);
                let five: Result<Vec<String>, Throwable> =
                    (0..5).map(|_| random(&r, op, *a, *b)).collect();
                res(five.map(|five| five.join(" ")))
            }
            [D(x)] => ok(jvm::double::to_string(jvm::strict_math::log(
                f64::from_bits(*x),
            ))),
            [L(seed), I(n)] => ok(shuffled(&Random::new(*seed), *n)),
            _ => {
                let r = Random::new(1);
                let mut texts = Vec::new();
                for op in [11, 0, 11, 0, 11] {
                    texts.push(random(&r, RANDOM_OPS[op], 0, 0).unwrap());
                }
                r.set_seed(1);
                texts.push(random(&r, RANDOM_OPS[11], 0, 0).unwrap());
                ok(texts.join(" "))
            }
        };
        fails.check((op, args), &got, want);
    }
    fails.report();
    let (seed, runs, want, logs) = RANDOM_SWEEP;
    let (mut g, mut d) = (Rng(seed), Digest::new());
    for _ in 0..runs {
        let r = Random::new(g.next() as i64);
        for _ in 0..40 {
            let op = RANDOM_OPS[g.below(12) as usize];
            let mut number = || {
                let bits = g.next() as i64;
                bits >> g.below(64)
            };
            let (mut x, mut y) = (number(), number());
            if !op.contains("Long") {
                (x, y) = (i64::from(x as i32), i64::from(y as i32));
            }
            d.add(&res(random(&r, op, x.min(y), x.max(y))));
        }
        d.add(&shuffled(&r, g.below(20) as i32));
    }
    assert_eq!(d.0, want);
    let mut d = Digest::new();
    for _ in 0..20 * runs {
        let x = (g.next() >> 11) as f64 * 0.5f64.powi(53);
        let x = x * 0.5f64.powi((g.below(3) * g.below(60)) as i32);
        let log = if x == 0.0 {
            0.0
        } else {
            jvm::strict_math::log(x)
        };
        d.add(&rs(&jvm::double::to_string(log)));
    }
    assert_eq!(d.0, logs);
}

// ----------------------------------------------------------- Throwable

/// The same exceptions as in `JvmExpected.java`.
fn thrown(name: &str) -> Throwable {
    let runtime = |message: &str| Throwable::new("java.lang.RuntimeException", message);
    let state = |message: &str| Throwable::new("java.lang.IllegalStateException", message);
    let io = |message: &str| Throwable::new("java.io.IOException", message);
    let own = |message: &str| state(message).declared_as(&["JvmExpected$AppException"]);
    let not_found = || {
        let classes = ["JvmExpected$NotFound", "JvmExpected$AppException"];
        state("no such key")
            .with_cause(None::<Throwable>)
            .declared_as(&classes)
    };
    match name {
        "message" => runtime("boom"),
        "no message" => Throwable::without_message("java.lang.IllegalStateException"),
        "null message" => Throwable::new("java.lang.IllegalStateException", None::<JString>),
        "empty message" => state(""),
        "hangul" => {
            let message = js("\u{d55c}\u{ae00} \u{1F600} \u{10D83D}");
            Throwable::new("java.lang.IllegalArgumentException", message)
        }
        "cause" => runtime("outer").with_cause(io("inner")),
        "cause only" => Throwable::from_cause("java.lang.RuntimeException", io("inner")),
        "null cause" => Throwable::from_cause("java.lang.RuntimeException", None),
        "chain" => {
            let last = Throwable::without_message("java.lang.ArithmeticException");
            Throwable::from_cause(
                "java.lang.RuntimeException",
                state("middle").with_cause(last),
            )
        }
        "lines" => runtime("one\ntwo"),
        "suppressed" => {
            let e = runtime("top").with_cause(io("cause"));
            let first = state("first").with_cause(Throwable::new("java.lang.Error", "its cause"));
            first.add_suppressed(&runtime("deeper")).unwrap();
            e.add_suppressed(&first).unwrap();
            e.add_suppressed(&state("second")).unwrap();
            e
        }
        "suppressed twice" => {
            let (e, s) = (runtime("top"), runtime("again"));
            e.add_suppressed(&s).unwrap();
            e.add_suppressed(&s).unwrap();
            e
        }
        "circle" => {
            let e = runtime("e");
            e.add_suppressed(&runtime("s").with_cause(e.clone()))
                .unwrap();
            e
        }
        "own" => not_found(),
        "own with cause" => own("outer").with_cause(not_found()),
        other => panic!("{other}"),
    }
}

#[test]
fn throwables_match_the_jdk() {
    let mut fails = Fails::default();
    let text = |e: Throwable| rs(&e.to_jstring());
    for (op, args, want) in THROWABLES {
        let got = match (*op, *args) {
            ("uncaught", [S(name)]) => ok(jvm::system::uncaught_text(&thrown(name))),
            ("toString", [S(name)]) => ok(text(thrown(name))),
            ("getMessage", [S(name)]) => ok(thrown(name).get_message()),
            ("getCause", [S(name)]) => ok(thrown(name).get_cause().map(text)),
            ("getSuppressed", [S(name)]) => {
                let all: Vec<String> = thrown(name)
                    .get_suppressed()
                    .into_iter()
                    .map(text)
                    .collect();
                ok(format!("[{}]", all.join(", ")))
            }
            ("addSuppressed", []) => {
                let e = thrown("message");
                res(e.add_suppressed(&e).map(|()| ""))
            }
            ("superclasses", [S(class)]) => {
                let e = Throwable::without_message(class);
                let own = e.clone().declared_as(&["app.Own", "app.Base"]);
                let mut supers = Vec::new();
                let mut classes: Vec<&str> = jvm_exceptions();
                classes.push("java.lang.Throwable");
                for name in classes {
                    assert_eq!(e.is_instance(name), own.is_instance(name));
                    if e.is_instance(name) {
                        supers.push(name);
                    }
                }
                assert!(own.is_instance("app.Own") && own.is_instance("app.Base"));
                assert!(!e.is_instance("app.Own") && !own.is_instance("app.Other"));
                // From the class itself up: each is an instance of the next.
                supers.sort_by_key(|name| {
                    let e = Throwable::without_message(name);
                    std::cmp::Reverse(supers_of(&e))
                });
                ok(supers.join(" "))
            }
            other => panic!("{other:?}"),
        };
        fails.check((op, args), &got, want);
    }
    fails.report();
    // Two references to one exception are equal, two alike are not.
    let e = thrown("message");
    assert!(e == e.clone() && e != thrown("message"));
}

/// Every class of the rows.
fn jvm_exceptions() -> Vec<&'static str> {
    THROWABLES
        .iter()
        .filter_map(|(op, args, _)| match (*op, *args) {
            ("superclasses", [S(class)]) if *class != "java.lang.Throwable" => Some(*class),
            _ => None,
        })
        .collect()
}

/// How many classes `e` is an instance of.
fn supers_of(e: &Throwable) -> usize {
    let known = jvm_exceptions();
    known.into_iter().filter(|name| e.is_instance(name)).count()
}

#[test]
fn printf_writes_what_comes_before_a_failure() {
    use jvm::system::write_format;
    let mut out = Vec::new();
    let text = js("\u{d55c}\u{10D83D}");
    write_format(&mut out, "%s %d%n", &[jvm::v(&text), jvm::v(&7)]).unwrap();
    assert_eq!(out, "\u{d55c}? 7\n".as_bytes());
    out.clear();
    let error = write_format(&mut out, "a%db%d", &[jvm::v(&1)]).unwrap_err();
    assert_eq!(out, b"a1b");
    assert_eq!(
        error.to_string(),
        "java.util.MissingFormatArgumentException: Format specifier '%d'"
    );
}

// ------------------------------------------------ what is not known here

/// Each call stops the program with a message that names it, and does not
/// give a result that the JDK would not.
#[test]
fn what_is_not_known_stops_with_a_message() {
    fn stops<T>(call: impl FnOnce() -> T, what: &str) {
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            call();
        }));
        let message = match stopped {
            Ok(()) => "no stop".to_string(),
            Err(e) => *e.downcast::<String>().unwrap(),
        };
        let want = format!("{what} is outside rustport's JVM runtime");
        assert_eq!(message, want);
    }
    use jvm::math::pow;
    stops(|| pow(1.05, 10.0), "Math.pow(1.05, 10.0)");
    stops(|| pow(10.0, 23.0), "Math.pow(10.0, 23.0)");
    stops(|| pow(10.0, -1.0), "Math.pow(10.0, -1.0)");
    stops(|| pow(3.0, 40.0), "Math.pow(3.0, 40.0)");
    stops(|| pow(2.0, 0.5), "Math.pow(2.0, 0.5)");
    stops(|| pow(2.0, -1075.0), "Math.pow(2.0, -1075.0)");
    for c in ["a", "A", "tY"] {
        let conversion = &c[..1];
        let what = format!("the conversion %{conversion} of String.format");
        stops(|| jvm::format!(format!("%{c}"), 1.0), &what);
    }
    for regex in ["\\s+", "a|b", "[ab]", ".", "x*", "\\d", "(a)", "^a"] {
        let what = format!("split by the regular expression {regex}");
        stops(|| js("a b").split(regex), &what);
    }
    let sigma = "toLowerCase of a capital sigma next to this character";
    for word in [
        "\u{391}\u{3a3}'s",
        "\u{aa}\u{3a3}",
        "\u{391}\u{3a3}\u{ba}",
        "\u{24d0}\u{3a3}",
        "a\u{10428}\u{3a3}",
    ] {
        stops(|| js(word).to_lower_case(), sigma);
    }
    let wide = || Random::new(1).next_double_in(-f64::MAX, f64::MAX);
    stops(wide, "nextDouble with so wide a range");
    let unknown = Throwable::new("java.sql.SQLException", "x");
    assert!(unknown.is_instance("java.sql.SQLException"));
    let what = "the superclass of java.sql.SQLException";
    stops(|| unknown.is_instance("java.lang.Exception"), what);
    let what = "the hash code of a java.lang.StringBuilder, which changes from run to run,";
    stops(|| jvm::format!("%h", StringBuilder::new()), what);
    let what = "the text of a java.util.Random, which has no toString(),";
    stops(|| jvm::string_of(&Random::new(1)), what);
}

/// A loop over the places of a long text looks at them, and does not copy
/// the text for each.
#[test]
fn looking_in_a_long_text_does_not_copy_it() {
    let text = JString::new(&"the quick brown fox\n".repeat(50));
    let copies = || jvm::COPIES.get();
    let before = copies();
    let mut found = [0; 4];
    for i in 0..text.length() {
        found[0] += i32::from(text.starts_with_at("fox", i));
        found[1] += i32::from(text.index_of_from(0x0A_u16, i) == i);
        found[2] += i32::from(text.last_index_of_from("quick", i) == i);
        found[3] += i32::from(text.starts_with("fox") || text.ends_with("x"));
    }
    assert_eq!((found, copies() - before), ([50, 50, 50, 0], 0));
}

/// Texts with the same `hashCode()` are apart in a map of Rust.
#[test]
fn texts_with_the_same_hash_code_hash_apart() {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    let hash = |s: &JString| BuildHasherDefault::<DefaultHasher>::default().hash_one(s);
    let (a, b) = (js("Aa"), js("BB"));
    assert_eq!(a.hash_code(), b.hash_code());
    assert_ne!(hash(&a), hash(&b));
    let wide = |last: u16| JString::from_units(&[0xAC00, last]);
    assert_eq!(hash(&wide(0x61)), hash(&js("\u{AC00}a")));
    assert_ne!(hash(&wide(0x61)), hash(&wide(0x62)));
}

/// Dropping a chain of causes does not go one call deeper for each.
#[test]
fn a_long_chain_of_causes_can_be_dropped() {
    let error = || Throwable::new("java.lang.RuntimeException", "again");
    let mut last = error();
    for i in 0..300_000 {
        let next = error();
        if i % 2 == 0 {
            next.add_suppressed(&last).unwrap();
            last = next;
        } else {
            last = next.with_cause(last);
        }
    }
    let shared = last.get_cause().unwrap();
    drop(last);
    assert_eq!(shared.get_suppressed().length(), 1);
}

/// What rows of a table do not reach.
#[test]
fn small_functions() {
    let b = StringBuilder::from_text("ab");
    assert_eq!(format!("{b} {b:?}"), "ab \"ab\"");
    assert!(!b.is_empty() && StringBuilder::new().is_empty());
    let chars = Array::of([0x63, 0xD83D]);
    assert_eq!(b.append_chars(&chars).length(), 4);
    assert_eq!(jvm::string_of(&b), js("abc\u{10D83D}"));
    // No code point, so nothing to replace; and a `None` in a message.
    assert_eq!(js("ab").replace(-1, 0x63), "ab");
    let e = Throwable::new("java.lang.Error", js("m").to_string());
    assert_eq!(
        format!("{e} {e:?}"),
        "java.lang.Error: m java.lang.Error: m"
    );
    assert_eq!(jvm::string_of(&Some(e)), "java.lang.Error: m");
    let mut words = std::collections::HashSet::new();
    assert!(words.insert(js("a")) && !words.insert(js("a")));
    let mut m: Map<i32> = RawHashMap::new();
    assert!(m.is_empty() && m.put(1, 2).is_none() && !m.is_empty());
}

/// A class of the program may have a method `value()`, as any record with a
/// component of that name has. The macros still take the object.
#[test]
fn the_macros_do_not_call_a_method_of_the_program() {
    #[derive(Clone)]
    struct Coin;
    impl Coin {
        #[allow(dead_code)]
        fn value(&self) -> jvm::V {
            jvm::v("what is in it")
        }
    }
    impl jvm::Object for Coin {
        fn class_name(&self) -> &str {
            "Coin"
        }
        fn equals(&self, _: &Coin) -> bool {
            true
        }
        fn hash_code(&self) -> i32 {
            7
        }
        fn to_jstring(&self) -> jvm::JString {
            "a coin".into()
        }
    }
    assert_eq!(
        jvm::concat!("x ", Coin, &Coin, 1, "y").to_string(),
        "x a coina coin1y"
    );
    let text = jvm::format!("%s %d", Coin, 2).unwrap();
    assert_eq!(text.to_string(), "a coin 2");
    assert_eq!(jvm::hash!(Coin), 31 + 7);
}
