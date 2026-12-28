//! JavaScript behavior the converted program relies on, written by rustport
//! (the same file for every TypeScript conversion). Strings are measured,
//! padded, trimmed and compared the way JavaScript does it (UTF-16 code
//! units, the JavaScript whitespace set); numbers print like `String(n)`;
//! JSON prints like `JSON.stringify`; the `path_` functions are those of
//! `node:path`; the process functions stand in for `process.argv`,
//! `process.stdout.write` and `process.exitCode`.

#![allow(dead_code)]

use std::cmp::Ordering;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicI32, Ordering as AtomicOrdering};

// ---------------------------------------------------------------- numbers

/// `String(n)`, `` `${n}` ``, `n.toString()`.
pub fn number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let (digits, exponent) = shortest_digits(n.abs());
    let k = digits.len() as i32;
    let point = exponent + 1;
    let body = if k <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if 0 < point && point <= 21 {
        let (int, frac) = digits.split_at(point as usize);
        format!("{int}.{frac}")
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let e = point - 1;
        let e = if e >= 0 {
            format!("+{e}")
        } else {
            e.to_string()
        };
        let (first, rest) = digits.split_at(1);
        if rest.is_empty() {
            format!("{first}e{e}")
        } else {
            format!("{first}.{rest}e{e}")
        }
    };
    format!("{sign}{body}")
}

/// The shortest digits that read back as a positive finite `x` and the
/// decimal exponent of the first one. When two such forms are equally near,
/// JavaScript takes the even last digit and Rust the larger one:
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

/// `n.toFixed(digits)` for `|n| < 1e21`. Halves round away from zero, as in
/// JavaScript, when the decimal expansion of `n` is exactly a half.
pub fn to_fixed(n: f64, digits: usize) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return number_to_string(n);
    }
    let exact = format!("{:.*}", digits + 30, n);
    let rounded = format!("{:.*}", digits, n);
    let tail = &exact[exact.len() - 30..];
    if tail.starts_with('5') && tail[1..].chars().all(|c| c == '0') {
        // An exact half: JavaScript rounds up in magnitude.
        let step = 10f64.powi(-(digits as i32));
        let up = if n < 0.0 {
            n - step / 2.0
        } else {
            n + step / 2.0
        };
        return format!("{:.*}", digits, up);
    }
    if n == 0.0 {
        // -0 is written as 0; a negative number that rounds to zero keeps
        // its sign ((-0.0001).toFixed(2) is "-0.00").
        return rounded.trim_start_matches('-').to_string();
    }
    rounded
}

/// `Number(s)`: the whole string must be a number literal (after trimming
/// whitespace); the empty string is 0; anything else is `NaN`.
pub fn parse_number(s: &str) -> f64 {
    let t = trim(s);
    if t.is_empty() {
        return 0.0;
    }
    let (sign, unsigned) = match t.as_bytes()[0] {
        b'-' => (-1.0, &t[1..]),
        b'+' => (1.0, &t[1..]),
        _ => (1.0, t.as_str()),
    };
    if unsigned == "Infinity" {
        return sign * f64::INFINITY;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return match u128::from_str_radix(rest, radix) {
                Ok(v) if !rest.is_empty() => v as f64,
                _ => f64::NAN,
            };
        }
    }
    let valid = !unsigned.is_empty()
        && unsigned
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        && unsigned
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '.');
    if !valid {
        return f64::NAN;
    }
    unsigned.parse::<f64>().map_or(f64::NAN, |v| sign * v)
}

/// `parseInt(s, radix)`; `radix` `None` means 10, or 16 for a `0x` prefix.
pub fn parse_int(s: &str, radix: Option<u32>) -> f64 {
    let t = trim_start(s);
    let (sign, mut rest) = match t.as_bytes().first() {
        Some(b'-') => (-1.0, &t[1..]),
        Some(b'+') => (1.0, &t[1..]),
        _ => (1.0, t.as_str()),
    };
    let mut radix = radix.unwrap_or(0);
    if (radix == 0 || radix == 16) && (rest.starts_with("0x") || rest.starts_with("0X")) {
        rest = &rest[2..];
        radix = 16;
    }
    if radix == 0 {
        radix = 10;
    }
    if !(2..=36).contains(&radix) {
        return f64::NAN;
    }
    let digits: String = rest.chars().take_while(|c| c.is_digit(radix)).collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    let mut value = 0.0;
    for c in digits.chars() {
        value = value * radix as f64 + c.to_digit(radix).expect("a digit") as f64;
    }
    sign * value
}

/// `parseFloat(s)`: the longest number literal at the start, else `NaN`.
pub fn parse_float(s: &str) -> f64 {
    let t = trim_start(s);
    let bytes = t.as_bytes();
    let mut end = 0;
    let mut best = None;
    if t.starts_with("Infinity") || t.starts_with("+Infinity") {
        return f64::INFINITY;
    }
    if t.starts_with("-Infinity") {
        return f64::NEG_INFINITY;
    }
    while end < bytes.len() && (bytes[end].is_ascii_digit() || b"+-.eE".contains(&bytes[end])) {
        end += 1;
        if let Ok(v) = t[..end].parse::<f64>() {
            best = Some(v);
        }
    }
    best.unwrap_or(f64::NAN)
}

/// `Math.round(n)`: halves round up (toward +Infinity).
pub fn math_round(n: f64) -> f64 {
    (n + 0.5).floor()
}

/// The `Ordering` of a comparator result for `sort_by` (`NaN` is equal).
pub fn ordering(n: f64) -> Ordering {
    if n < 0.0 {
        Ordering::Less
    } else if n > 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// `n | 0` and the other 32-bit integer conversions (`ToInt32`).
pub fn to_int32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    (n.trunc() as i64 & 0xffff_ffff) as u32 as i32
}

// ---------------------------------------------------------------- strings

/// `s.length`: UTF-16 code units.
pub fn len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// A string from UTF-16 code units cut out of a JavaScript string. A cut
/// that splits a surrogate pair leaves an unpaired surrogate, which a Rust
/// string cannot hold: it becomes U+FFFD, the bytes Node writes for it to
/// stdout or a file (`ef bf bd`), and one UTF-16 unit, so `length` is the
/// same. `JSON.stringify`, `charCodeAt` and the halves joined again still
/// differ (issue #52, `docs/convert.md`).
fn from_units(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn pad(s: &str, width: usize, fill: &str) -> String {
    let have = len(s);
    if have >= width || fill.is_empty() {
        return String::new();
    }
    let units: Vec<u16> = fill.encode_utf16().cycle().take(width - have).collect();
    from_units(&units)
}

/// `s.padStart(width, fill)`; `fill` is usually `" "`.
pub fn pad_start(s: &str, width: usize, fill: &str) -> String {
    format!("{}{s}", pad(s, width, fill))
}

/// `s.padEnd(width, fill)`; `fill` is usually `" "`.
pub fn pad_end(s: &str, width: usize, fill: &str) -> String {
    format!("{s}{}", pad(s, width, fill))
}

/// JavaScript whitespace and line terminators (what `trim` removes),
/// including the byte order mark U+FEFF.
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `s.trim()`.
pub fn trim(s: &str) -> String {
    s.trim_matches(is_space).to_string()
}

/// `s.trimStart()`.
pub fn trim_start(s: &str) -> String {
    s.trim_start_matches(is_space).to_string()
}

/// `s.trimEnd()`.
pub fn trim_end(s: &str) -> String {
    s.trim_end_matches(is_space).to_string()
}

/// `a < b` on strings and the default `sort()` order: UTF-16 code units.
pub fn compare_strings(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// `s.slice(start, end)` with UTF-16 indexes (negative counts from the end).
pub fn slice(s: &str, start: f64, end: Option<f64>) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    let n = units.len() as f64;
    let at = |i: f64| -> usize {
        let i = if i.is_nan() { 0.0 } else { i.trunc() };
        (if i < 0.0 { (n + i).max(0.0) } else { i.min(n) }) as usize
    };
    let (from, to) = (at(start), at(end.unwrap_or(n)));
    if from >= to {
        String::new()
    } else {
        from_units(&units[from..to])
    }
}

/// `JSON.stringify(s)` for a string: the quoted, escaped form.
pub fn json_quote(s: &str) -> String {
    serde_json::to_string(s).expect("strings always serialize")
}

// ------------------------------------------------------------------ locale

/// Stops the program where Node goes on with an answer this runtime does
/// not know. A panic, not an error value: the program must not catch it and
/// go on with something else.
fn outside_v1(what: &str) -> ! {
    panic!("{what} is outside rustport v1")
}

/// Characters in the order of their primary weights in ICU's root
/// collation, which `en-US` uses: ASCII and Latin-1 without the letters
/// with an accent, the upper-case letters and the compatibility forms of
/// other characters (`collation_elements` has those). U+2044 is only here
/// for `¼`, `½` and `¾`.
const COLLATION_ORDER: &str = "\t\n\u{b}\u{c}\r\u{85} _-,;:!¡?¿.·'\"«»()[]{}§¶@*/\\&#%`´^¯¨¸°©®+±÷×<=>¬|¦~\u{2044}¤¢$£¥0123456789abcdefghijklmnopqrstuvwxyzþµ";

/// Latin-1 letters with an accent: the letter, then its accented forms in
/// the order of their secondary weights.
const COLLATION_ACCENTS: &[(char, &str)] = &[
    ('a', "áàâåäã"),
    ('c', "ç"),
    ('d', "ð"),
    ('e', "éèêë"),
    ('i', "íìîï"),
    ('n', "ñ"),
    ('o', "óòôöõø"),
    ('u', "úùûü"),
    ('y', "ýÿ"),
];

/// One collation element: the primary weight (0 for an accent), the
/// secondary weight (0 unless it is an accent) and the tertiary weight
/// (0 plain, 1 upper case, 2 a compatibility form such as `²`).
type CollationElement = (u32, u8, u8);

/// Weights are this far apart, so that the numbers of `numeric` fit
/// between `0` and `1`.
const COLLATION_STEP: u32 = 1000;

/// The primary weight of a character of `COLLATION_ORDER`, else 0.
fn collation_weight(c: char) -> u32 {
    static WEIGHTS: std::sync::OnceLock<Vec<(char, u32)>> = std::sync::OnceLock::new();
    let weights = WEIGHTS.get_or_init(|| {
        let mut all: Vec<(char, u32)> = COLLATION_ORDER
            .chars()
            .zip(1..)
            .map(|(c, i)| (c, i * COLLATION_STEP))
            .collect();
        all.sort();
        all
    });
    weights
        .binary_search_by_key(&c, |(c, _)| *c)
        .map_or(0, |at| weights[at].1)
}

/// Adds the collation elements of `c`; `false` for a character whose order
/// this runtime does not know.
fn collation_elements(c: char, out: &mut Vec<CollationElement>) -> bool {
    let weight = collation_weight;
    // Control characters and the soft hyphen have no weight at all (tab,
    // the line ends and U+0085 are white space, in `COLLATION_ORDER`).
    if c == '\u{ad}' || (c.is_control() && weight(c) == 0) {
        return true;
    }
    // A Hangul syllable is its two or three letters: first consonants
    // before vowels before last consonants, all after Latin.
    if ('가'..='힣').contains(&c) {
        let n = c as u32 - '가' as u32;
        out.push((1_000_000 + n / 588, 0, 0));
        out.push((2_000_000 + n / 28 % 21, 0, 0));
        let last = n % 28;
        if last > 0 {
            out.push((3_000_000 + last, 0, 0));
        }
        return true;
    }
    let upper = c.is_ascii_uppercase() || (('À'..='Þ').contains(&c) && c != '×');
    let lower = if upper {
        char::from_u32(c as u32 + 0x20).unwrap_or(c)
    } else {
        c
    };
    let case = u8::from(upper);
    // Another character's compatibility form, or several.
    let same_as = match lower {
        '\u{a0}' => " ",
        'ª' => "a",
        'º' => "o",
        '¹' => "1",
        '²' => "2",
        '³' => "3",
        '¼' => "1\u{2044}4",
        '½' => "1\u{2044}2",
        '¾' => "3\u{2044}4",
        _ => "",
    };
    if !same_as.is_empty() {
        out.extend(same_as.chars().map(|c| (weight(c), 0, 2)));
        return true;
    }
    if let 'æ' | 'ß' = lower {
        let (first, second) = if lower == 'æ' {
            ('a', 'e')
        } else {
            ('s', 's')
        };
        out.push((weight(first), 0, case));
        out.push((0, u8::MAX, 0));
        out.push((weight(second), 0, case));
        return true;
    }
    let accented = COLLATION_ACCENTS.iter().find_map(|(letter, forms)| {
        let at = forms.chars().position(|f| f == lower)?;
        Some((*letter, at as u8 + 1))
    });
    let letter = accented.map_or(lower, |(letter, _)| letter);
    if weight(letter) == 0 || letter == '\u{2044}' {
        return false;
    }
    out.push((weight(letter), 0, case));
    if let Some((_, accent)) = accented {
        out.push((0, accent, 0));
    }
    true
}

/// The collation elements of `s`; with `numeric`, a run of digits is one
/// number: its length without leading zeros, then its digits.
fn collation_key(s: &str, numeric: bool) -> Vec<CollationElement> {
    let mut out = Vec::with_capacity(s.len() + 1);
    let mut rest = s.chars().peekable();
    while let Some(c) = rest.next() {
        if numeric && c.is_ascii_digit() {
            let mut run = String::from(c);
            while let Some(d) = rest.next_if(char::is_ascii_digit) {
                run.push(d);
            }
            let value = run.trim_start_matches('0');
            if value.len() > 254 {
                outside_v1("localeCompare of a number longer than 254 digits");
            }
            out.push((collation_weight('0') + 1 + value.len() as u32, 0, 0));
            out.extend(value.chars().map(|d| (collation_weight(d), 0, 0)));
        } else if matches!(c, 'l' | 'L') && rest.next_if_eq(&'·').is_some() {
            // `l·` (Catalan) is one letter, an `l` with an accent.
            out.push((collation_weight('l'), 0, u8::from(c == 'L')));
            out.push((0, u8::MAX, 0));
        } else if (numeric && "¹²³¼½¾".contains(c)) || !collation_elements(c, &mut out) {
            outside_v1(&format!(
                "localeCompare of the character {c:?} (U+{:04X})",
                c as u32
            ));
        }
    }
    out
}

/// `a.localeCompare(b)`, also with `undefined`, `"en"` or `"en-US"` as the
/// locale: -1, 0 or 1 in Node's `en-US` order (letters first, then accents,
/// then lower before upper case), which is not the order of `<`. In a sort:
/// `xs.sort_by(|a, b| js::ordering(js::locale_compare(a, b)))`. A character
/// outside ASCII, Latin-1 and the Hangul syllables stops the program with a
/// message.
pub fn locale_compare(a: &str, b: &str) -> f64 {
    locale_compare_with(a, b, false, "variant")
}

/// `a.localeCompare(b, "en-US", { numeric, sensitivity })`: with `numeric`
/// a run of digits compares by its value (`"a2"` before `"a10"`);
/// `sensitivity` is `"variant"` (the default), `"accent"` (case makes no
/// difference) or `"base"` (accents make none either).
pub fn locale_compare_with(a: &str, b: &str, numeric: bool, sensitivity: &str) -> f64 {
    let levels = match sensitivity {
        "variant" => 3,
        "accent" => 2,
        "base" => 1,
        other => outside_v1(&format!("localeCompare with sensitivity {other:?}")),
    };
    if a == b {
        return 0.0;
    }
    let (x, y) = (collation_key(a, numeric), collation_key(b, numeric));
    let primary =
        |v: &[CollationElement]| -> Vec<u32> { v.iter().map(|e| e.0).filter(|p| *p > 0).collect() };
    let mut order = primary(&x).cmp(&primary(&y));
    if levels > 1 {
        order = order.then_with(|| x.iter().map(|e| e.1).cmp(y.iter().map(|e| e.1)));
    }
    if levels > 2 {
        order = order.then_with(|| x.iter().map(|e| e.2).cmp(y.iter().map(|e| e.2)));
    }
    f64::from(order as i8)
}

/// `n.toLocaleString()`, also with `undefined`, `"en"` or `"en-US"` as the
/// locale, and `new Intl.NumberFormat("en-US").format(n)`: `1,234.568`, at
/// most three fraction digits, halves of the printed number away from zero.
pub fn to_locale_string(n: f64) -> String {
    group_digits(n, 0, 3)
}

/// `n.toLocaleString("en-US", { minimumFractionDigits, maximumFractionDigits })`
/// and `new Intl.NumberFormat("en-US", { .. }).format(n)`; `None` for an
/// option the original leaves out. Digits outside 0..=100, or a minimum
/// above the maximum, throw `RangeError`.
pub fn to_locale_string_with(
    n: f64,
    minimum_fraction_digits: Option<f64>,
    maximum_fraction_digits: Option<f64>,
) -> Result<String, JsError> {
    let range_error =
        |name: &str| JsError::new("RangeError", &format!("{name} value is out of range."));
    let digits = |value: Option<f64>, name: &str| match value {
        Some(v) if !(0.0..=100.0).contains(&v) => Err(range_error(name)),
        other => Ok(other.map(|v| v.floor() as usize)),
    };
    let min = digits(minimum_fraction_digits, "minimumFractionDigits")?;
    let max = digits(maximum_fraction_digits, "maximumFractionDigits")?;
    let (min, max) = match (min, max) {
        (None, max) => (0, max.unwrap_or(3)),
        (Some(min), None) => (min, min.max(3)),
        (Some(min), Some(max)) if min > max => return Err(range_error("maximumFractionDigits")),
        (Some(min), Some(max)) => (min, max),
    };
    Ok(group_digits(n, min, max))
}

/// ICU's `en-US` decimal format: the shortest digits that read back as `n`
/// (not its exact value: `1.005` is a half), rounded half away from zero to
/// `max` fraction digits, with at least `min` of them and `,` every three.
fn group_digits(n: f64, min: usize, max: usize) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    let sign = if n.is_sign_negative() { "-" } else { "" };
    if n.is_infinite() {
        return format!("{sign}∞");
    }
    let (digits, exponent) = shortest_digits(n.abs());
    let (mut digits, mut point) = (digits.into_bytes(), i64::from(exponent) + 1);
    let keep = point + max as i64;
    if keep < digits.len() as i64 {
        let up = keep >= 0 && digits[keep as usize] >= b'5';
        digits.truncate(keep.max(0) as usize);
        if up {
            while digits.last() == Some(&b'9') {
                digits.pop();
            }
            match digits.last_mut() {
                Some(last) => *last += 1,
                None => {
                    digits.push(b'1');
                    point += 1;
                }
            }
        }
    }
    let digit = |at: i64| -> char {
        let found = usize::try_from(at).ok().and_then(|at| digits.get(at));
        found.map_or('0', |d| *d as char)
    };
    let mut out = String::from(sign);
    let whole = point.max(1);
    for i in 0..whole {
        if i > 0 && (whole - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit(point - whole + i));
    }
    let mut fraction: String = (0..max as i64).map(|i| digit(point + i)).collect();
    while fraction.len() > min && fraction.ends_with('0') {
        fraction.pop();
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(&fraction);
    }
    out
}

// ------------------------------------------------------------------- JSON

/// `JSON.stringify(value, null, indent)`; `indent` 0 is the compact form.
/// `None` fields marked to be skipped are left out like `undefined`; other
/// `None` values are `null`; numbers print like [`number_to_string`] and
/// non-finite numbers as `null`. Object keys print in JavaScript order:
/// array indexes (`"0"`, `"10"`) first, ascending, then the rest in their
/// order ([`Object`] keeps that order for objects whose keys change).
pub fn json_stringify<T: serde::Serialize + ?Sized>(value: &T, indent: usize) -> String {
    let value = serde_json::to_value(value).expect("the value converts to JSON");
    let mut out = String::new();
    write_json(&mut out, &value, indent, 0);
    out
}

fn write_json(out: &mut String, value: &serde_json::Value, indent: usize, level: usize) {
    use serde_json::Value;
    let newline = |out: &mut String, level: usize| {
        if indent > 0 {
            out.push('\n');
            out.push_str(&" ".repeat(indent * level));
        }
    };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(number) => match number.as_f64() {
            Some(f) if number.is_f64() => {
                if f.is_finite() {
                    out.push_str(&number_to_string(f));
                } else {
                    out.push_str("null");
                }
            }
            _ => out.push_str(&number.to_string()),
        },
        Value::String(s) => out.push_str(&json_quote(s)),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, level + 1);
                write_json(out, item, indent, level + 1);
            }
            newline(out, level);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (key, item)) in js_entries(map).into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, level + 1);
                out.push_str(&json_quote(key));
                out.push(':');
                if indent > 0 {
                    out.push(' ');
                }
                write_json(out, item, indent, level + 1);
            }
            newline(out, level);
            out.push('}');
        }
    }
}

/// The entries of `map` in the order JavaScript prints them: array indexes
/// first, ascending, then the rest (by reference: cloning the map would
/// copy the whole subtree at every level).
fn js_entries(
    map: &serde_json::Map<String, serde_json::Value>,
) -> Vec<(&String, &serde_json::Value)> {
    let mut entries: Vec<_> = map.iter().collect();
    if entries.iter().any(|(k, _)| is_array_index(k)) {
        entries.sort_by_key(|(k, _)| {
            if is_array_index(k) {
                (0, k.parse::<u64>().unwrap_or(0))
            } else {
                (1, 0)
            }
        });
    }
    entries
}

/// `value as T` for a value `JSON.parse` gave. JavaScript keeps the object
/// as it was read; a Rust type holds only what it declares. So the typed
/// value is written back as JSON and compared with `value`: when they
/// differ (a key `T` does not have, another key order, a missing field, a
/// value of another type), the program ends here with a message that says
/// where, before it can lose the data or make a value up.
pub fn json_as<T: serde::de::DeserializeOwned + serde::Serialize>(value: serde_json::Value) -> T {
    let (typed, difference) = json_typed(&value, false);
    if let Some(at) = difference {
        let at = json_shown(&at);
        panic!(
            "a JSON value does not fit its declared type (outside rustport v1): ${at} would not be written back as it was read"
        );
    }
    typed
}

/// `value as T` where the program reads only fields that `T` declares and
/// never writes the object or lists its keys: keys `T` does not have are
/// left out, and their order does not matter. A missing field and a value of
/// another type still end the program with a message.
pub fn json_as_declared<T: serde::de::DeserializeOwned + serde::Serialize>(
    value: serde_json::Value,
) -> T {
    let (typed, difference) = json_typed(&value, true);
    if let Some(at) = difference {
        let at = json_shown(&at);
        panic!(
            "a JSON value does not fit its declared type (outside rustport v1): ${at} is not as the type declares it"
        );
    }
    typed
}

/// The value of an optional field that the text has: `null` is no value of
/// `T`, and `None` would say that the field is not there.
pub fn json_given<'de, D, T>(value: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(value).map(Some)
}

/// `value` as `T`, and where the two differ ([`json_difference`]).
fn json_typed<T: serde::de::DeserializeOwned + serde::Serialize>(
    value: &serde_json::Value,
    declared_only: bool,
) -> (T, Option<String>) {
    let typed = T::deserialize(value).unwrap_or_else(|e| {
        let why = json_shown(&e.to_string());
        panic!("a JSON value does not fit its declared type (outside rustport v1): {why}")
    });
    let back = serde_json::to_value(&typed).expect("the value converts to JSON");
    let difference = json_difference(value, &back, declared_only);
    (typed, difference)
}

/// Text with keys and values of the data in it, for a message: characters
/// that control a terminal, end a line or turn its direction as visible
/// escapes, and of more than 200 characters the first and the last 100.
fn json_shown(text: &str) -> String {
    const ENDS: usize = 100;
    let count = text.chars().count();
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if count > 2 * ENDS && (ENDS..count - ENDS).contains(&i) {
            if i == ENDS {
                out.push_str(" ... ");
            }
        } else if c.is_control()
            || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// Where `read` and `back` first differ as JSON text, as a path
/// (`[0].note`), or `None`. `declared_only`: keys only `read` has, and the
/// order of keys, are no difference.
fn json_difference(
    read: &serde_json::Value,
    back: &serde_json::Value,
    declared_only: bool,
) -> Option<String> {
    use serde_json::Value;
    match (read, back) {
        // A number of the text may be an integer; a typed one is a double.
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => None,
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            a.iter().zip(b).enumerate().find_map(|(i, (a, b))| {
                json_difference(a, b, declared_only).map(|at| format!("[{i}]{at}"))
            })
        }
        (Value::Object(a), Value::Object(b)) if declared_only => {
            js_entries(b).into_iter().find_map(|(key, back)| {
                let Some(item) = a.get(key) else {
                    return Some(format!(".{key}"));
                };
                json_difference(item, back, declared_only).map(|at| format!(".{key}{at}"))
            })
        }
        (Value::Object(a), Value::Object(b)) => {
            let (a, b) = (js_entries(a), js_entries(b));
            for (i, (key, item)) in a.iter().enumerate() {
                let Some((other, back)) = b.get(i).filter(|(other, _)| other == key) else {
                    return Some(format!(".{key}"));
                };
                if let Some(at) = json_difference(item, back, declared_only) {
                    return Some(format!(".{other}{at}"));
                }
            }
            b.get(a.len()).map(|(key, _)| format!(".{key}"))
        }
        (a, b) if a == b => None,
        _ => Some(String::new()),
    }
}

/// `JSON.parse(text)`, read the way V8 reads it, so a `SyntaxError` has
/// Node's message and position for every kind of mistake (`Expected ','
/// or ']' after array element in JSON at position 3 (line 1 column 4)`,
/// `Unexpected token ']', "[1,]" is not valid JSON`, `Bad escaped
/// character`, ...; positions count UTF-16 units, as in JavaScript).
/// Numbers are JavaScript numbers: an integer literal stays an integer
/// when a double holds it exactly, anything else is a double (a literal
/// too large for a double is `null`). Object keys follow JavaScript
/// order: integer keys first, ascending, then the rest in text order; a
/// repeated key keeps its first place and its last value.
///
/// Arrays and objects nest at most [`JSON_MAX_DEPTH`] deep; deeper text
/// is `RangeError: Maximum call stack size exceeded`, an error the program
/// can catch, where Node reads it (Node reads a million levels). Within
/// that depth, the value also prints (`json_stringify`) and is freed
/// without running out of stack.
pub fn json_parse(text: &str) -> Result<serde_json::Value, JsError> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut parser = JsonParser {
        s: &units,
        pos: 0,
        depth: 0,
    };
    let parsed = parser.value().and_then(|value| {
        parser.space();
        if parser.pos < units.len() {
            Err(JsonFault::Message(
                "Unexpected non-whitespace character after JSON",
                parser.pos,
            ))
        } else {
            Ok(value)
        }
    });
    parsed.map_err(|fault| match fault {
        JsonFault::Depth => JsError::new("RangeError", "Maximum call stack size exceeded"),
        fault => JsError::new("SyntaxError", &json_message(&units, fault)),
    })
}

/// How deep `json_parse` nests arrays and objects. Parsing, printing and
/// freeing a value are recursive: 5000 levels take between 2 and 4 MiB of
/// a release build's stack, half the main thread's 8 MiB, where 50,000
/// overflowed it (an abort no `catch` sees).
pub const JSON_MAX_DEPTH: usize = 5000;

/// Where and why `JSON.parse` stopped, as V8 reports it.
enum JsonFault {
    /// Nested deeper than [`JSON_MAX_DEPTH`].
    Depth,
    /// The text ended where more was needed.
    End,
    /// A digit after a leading zero.
    Number(usize),
    /// A character that cannot start or continue what is read here.
    Token(usize),
    /// One of V8's specific messages, at a position.
    Message(&'static str, usize),
}

struct JsonParser<'a> {
    s: &'a [u16],
    pos: usize,
    /// Arrays and objects open around `pos`.
    depth: usize,
}

impl JsonParser<'_> {
    fn peek(&self) -> Option<u16> {
        self.s.get(self.pos).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(0x20 | 0x09 | 0x0a | 0x0d)) {
            self.pos += 1;
        }
    }

    fn digit(&self) -> bool {
        matches!(self.peek(), Some(c) if (u16::from(b'0')..=u16::from(b'9')).contains(&c))
    }

    fn value(&mut self) -> Result<serde_json::Value, JsonFault> {
        use serde_json::Value;
        self.space();
        let Some(c) = self.peek() else {
            return Err(JsonFault::End);
        };
        match u8::try_from(c).unwrap_or(0) {
            b'"' => self.string().map(Value::String),
            b'-' | b'0'..=b'9' => self.number(),
            b'{' | b'[' => {
                if self.depth == JSON_MAX_DEPTH {
                    return Err(JsonFault::Depth);
                }
                self.depth += 1;
                let nested = if c == u16::from(b'{') {
                    self.object()
                } else {
                    self.array()
                };
                self.depth -= 1;
                nested
            }
            b't' => self.literal("true", Value::Bool(true)),
            b'f' => self.literal("false", Value::Bool(false)),
            b'n' => self.literal("null", Value::Null),
            _ => Err(JsonFault::Token(self.pos)),
        }
    }

    fn literal(
        &mut self,
        word: &str,
        value: serde_json::Value,
    ) -> Result<serde_json::Value, JsonFault> {
        for b in word.bytes() {
            match self.peek() {
                None => return Err(JsonFault::End),
                Some(c) if c == u16::from(b) => self.pos += 1,
                Some(_) => return Err(JsonFault::Token(self.pos)),
            }
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<serde_json::Value, JsonFault> {
        let start = self.pos;
        let is = |p: &Self, b: u8| p.peek() == Some(u16::from(b));
        if is(self, b'-') {
            self.pos += 1;
            if !self.digit() {
                return Err(JsonFault::Message("No number after minus sign", self.pos));
            }
        }
        if is(self, b'0') {
            self.pos += 1;
            if self.digit() {
                return Err(JsonFault::Number(self.pos));
            }
        } else {
            while self.digit() {
                self.pos += 1;
            }
        }
        let mut integer = true;
        if is(self, b'.') {
            integer = false;
            self.pos += 1;
            if !self.digit() {
                return Err(JsonFault::Message(
                    "Unterminated fractional number",
                    self.pos,
                ));
            }
            while self.digit() {
                self.pos += 1;
            }
        }
        if is(self, b'e') || is(self, b'E') {
            integer = false;
            self.pos += 1;
            if is(self, b'+') || is(self, b'-') {
                self.pos += 1;
            }
            if !self.digit() {
                return Err(JsonFault::Message(
                    "Exponent part is missing a number",
                    self.pos,
                ));
            }
            while self.digit() {
                self.pos += 1;
            }
        }
        // ASCII digits, signs, `.` and `e` only: nothing is lost.
        let text = String::from_utf16_lossy(&self.s[start..self.pos]);
        // No let chains here: the generated crate is edition 2021.
        let exact = text
            .parse::<i64>()
            .ok()
            .filter(|n| integer && n.unsigned_abs() <= 1 << 53);
        if let Some(n) = exact {
            return Ok(serde_json::Value::from(n));
        }
        let n: f64 = text.parse().unwrap_or(f64::NAN);
        Ok(serde_json::Number::from_f64(n)
            .map_or(serde_json::Value::Null, serde_json::Value::Number))
    }

    fn string(&mut self) -> Result<String, JsonFault> {
        self.pos += 1;
        let mut out: Vec<u16> = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(JsonFault::Message("Unterminated string", self.pos));
            };
            if c == u16::from(b'"') {
                self.pos += 1;
                // `"\ud83d"` alone is a lone surrogate in JavaScript.
                return Ok(from_units(&out));
            }
            if c < 0x20 {
                return Err(JsonFault::Message(
                    "Bad control character in string literal",
                    self.pos,
                ));
            }
            self.pos += 1;
            if c != u16::from(b'\\') {
                out.push(c);
                continue;
            }
            let Some(e) = self.peek() else {
                return Err(JsonFault::End);
            };
            let plain = match u8::try_from(e).unwrap_or(0) {
                b'"' => Some(b'"'),
                b'\\' => Some(b'\\'),
                b'/' => Some(b'/'),
                b'b' => Some(0x08),
                b'f' => Some(0x0c),
                b'n' => Some(b'\n'),
                b'r' => Some(b'\r'),
                b't' => Some(b'\t'),
                _ => None,
            };
            if let Some(p) = plain {
                out.push(u16::from(p));
                self.pos += 1;
            } else if e == u16::from(b'u') {
                self.pos += 1;
                let mut code = 0u16;
                for _ in 0..4 {
                    let digit = self
                        .peek()
                        .and_then(|h| char::from_u32(u32::from(h)))
                        .and_then(|h| h.to_digit(16));
                    let Some(d) = digit else {
                        return Err(JsonFault::Message("Bad Unicode escape", self.pos));
                    };
                    code = code * 16 + d as u16;
                    self.pos += 1;
                }
                out.push(code);
            } else {
                return Err(JsonFault::Message("Bad escaped character", self.pos));
            }
        }
    }

    fn object(&mut self) -> Result<serde_json::Value, JsonFault> {
        self.pos += 1;
        let mut map = serde_json::Map::new();
        self.space();
        if self.peek() == Some(u16::from(b'}')) {
            self.pos += 1;
            return Ok(serde_json::Value::Object(map));
        }
        let mut first = true;
        loop {
            self.space();
            if self.peek() != Some(u16::from(b'"')) {
                return Err(JsonFault::Message(
                    if first {
                        "Expected property name or '}'"
                    } else {
                        "Expected double-quoted property name"
                    },
                    self.pos,
                ));
            }
            let key = self.string()?;
            self.space();
            if self.peek() != Some(u16::from(b':')) {
                return Err(JsonFault::Message(
                    "Expected ':' after property name",
                    self.pos,
                ));
            }
            self.pos += 1;
            let value = self.value()?;
            map.insert(key, value);
            self.space();
            match self.peek() {
                Some(0x2c) => {
                    self.pos += 1;
                    first = false;
                }
                Some(0x7d) => {
                    self.pos += 1;
                    return Ok(serde_json::Value::Object(js_key_order(map)));
                }
                _ => {
                    return Err(JsonFault::Message(
                        "Expected ',' or '}' after property value",
                        self.pos,
                    ));
                }
            }
        }
    }

    fn array(&mut self) -> Result<serde_json::Value, JsonFault> {
        self.pos += 1;
        let mut items = Vec::new();
        self.space();
        if self.peek() == Some(u16::from(b']')) {
            self.pos += 1;
            return Ok(serde_json::Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.space();
            match self.peek() {
                Some(0x2c) => self.pos += 1,
                Some(0x5d) => {
                    self.pos += 1;
                    return Ok(serde_json::Value::Array(items));
                }
                _ => {
                    return Err(JsonFault::Message(
                        "Expected ',' or ']' after array element",
                        self.pos,
                    ));
                }
            }
        }
    }
}

/// V8's message for a `JSON.parse` fault in `s` (UTF-16 units).
fn json_message(s: &[u16], fault: JsonFault) -> String {
    let at = |pos: usize| {
        // Lines end at \n, \r or \r\n; the column counts from 1.
        let (mut line, mut line_start, mut i) = (1, 0, 0);
        while i < pos {
            if s[i] == 0x0d && i + 1 < pos && s[i + 1] == 0x0a {
                i += 1;
            }
            if s[i] == 0x0a || s[i] == 0x0d {
                line += 1;
                line_start = i + 1;
            }
            i += 1;
        }
        format!(
            "at position {pos} (line {line} column {})",
            pos - line_start + 1
        )
    };
    let pos = match fault {
        JsonFault::End => return "Unexpected end of JSON input".to_string(),
        JsonFault::Number(pos) => return format!("Unexpected number in JSON {}", at(pos)),
        // V8: "... after JSON at position 2", the others "... in JSON at".
        JsonFault::Message(message, pos) if message.ends_with("JSON") => {
            return format!("{message} {}", at(pos));
        }
        JsonFault::Message(message, pos) => return format!("{message} in JSON {}", at(pos)),
        JsonFault::Token(pos) => pos,
        // `json_parse` makes this a RangeError; the text is the same.
        JsonFault::Depth => return "Maximum call stack size exceeded".to_string(),
    };
    // The whole input, encoded from a Rust string: nothing is lost.
    let text = String::from_utf16_lossy(s);
    if ["undefined", "NaN", "Infinity", "[object Object]"].contains(&text.as_str()) {
        return format!("\"{text}\" is not valid JSON");
    }
    let token = char::from_u32(u32::from(s[pos])).unwrap_or('\u{fffd}');
    // The whole text when it is short, else 10 units on each side. V8
    // writes the leading "..." from position 10 on, even though nothing
    // is cut off at exactly 10.
    let context = if s.len() <= 20 {
        format!("\"{text}\"")
    } else {
        let from = pos.saturating_sub(10);
        let to = (pos + 10).min(s.len());
        format!(
            "{}\"{}\"{}",
            if pos >= 10 { "..." } else { "" },
            from_units(&s[from..to]),
            if to < s.len() { "..." } else { "" }
        )
    };
    format!("Unexpected token '{token}', {context} is not valid JSON")
}

/// Whether `key` is an array index, which JavaScript puts before the other
/// keys of an object, in numeric order (`"0"`, `"10"`; not `"01"`, `"-1"`,
/// `"4294967295"`).
fn is_array_index(key: &str) -> bool {
    key == "0"
        || (!key.starts_with('0')
            && key.len() <= 10
            && key.bytes().all(|b| b.is_ascii_digit())
            && key.parse::<u64>().is_ok_and(|n| n < 4_294_967_295))
}

/// The keys of `map` in JavaScript order: array indexes ascending, then
/// the others in insertion order.
fn js_key_order(
    map: serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    if !map.keys().any(|k| is_array_index(k)) {
        return map;
    }
    let (mut indexes, others): (Vec<_>, Vec<_>) =
        map.into_iter().partition(|(k, _)| is_array_index(k));
    indexes.sort_by_key(|(k, _)| k.parse::<u64>().unwrap_or(0));
    indexes.into_iter().chain(others).collect()
}

/// A JavaScript object whose keys follow JavaScript's order, for objects
/// whose shape is not fixed: ones made by spreading (`{ ...p, start }`),
/// with keys added or deleted later, or with keys from data. A key keeps
/// its place when it is set again (also by a spread); a new key goes to
/// the end; a deleted key set again goes to the end; array indexes come
/// first in numeric order. `JSON.stringify` (`json_stringify`) prints it
/// in that order. Values are JSON values (`serde_json::Value`); `set` and
/// `spread` take anything serde serializes, so a struct spreads its fields
/// in declaration order, as a JavaScript object literal does.
///
/// What it cannot hold: `undefined` values (a `None` set is `null`, which
/// `JSON.stringify` prints where JavaScript leaves an `undefined` key out:
/// do not set the key, and mind that `keys` then lacks it), and spreads of
/// an array or a string (JavaScript gives index keys, `{ ..."ab" }` is
/// `{"0":"a","1":"b"}`; `spread` gives nothing: `set` each index instead).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Object(serde_json::Map<String, serde_json::Value>);

impl Object {
    /// `{}`.
    pub fn new() -> Object {
        Object::default()
    }

    /// `{ ...value }`: a copy of an object's keys and values (a struct's
    /// fields, a map's entries). Anything that is not an object gives `{}`,
    /// as spreading a number does.
    pub fn from_value<T: serde::Serialize + ?Sized>(value: &T) -> Object {
        let mut object = Object::new();
        object.spread(value);
        object
    }

    /// `o[key] = value`.
    pub fn set<T: serde::Serialize + ?Sized>(&mut self, key: &str, value: &T) {
        let value = serde_json::to_value(value).expect("the value converts to JSON");
        // serde_json's map keeps an existing key's place on insert.
        self.0.insert(key.to_string(), value);
    }

    /// `o = { ...o, ...value }`: each key of `value`, in its order, set on
    /// this object. Only objects spread: an array or a string adds nothing
    /// here (JavaScript adds its indexes as keys).
    pub fn spread<T: serde::Serialize + ?Sized>(&mut self, value: &T) {
        if let Ok(serde_json::Value::Object(map)) = serde_json::to_value(value) {
            for (key, item) in js_key_order(map) {
                self.0.insert(key, item);
            }
        }
    }

    /// `o[key]`; `None` is `undefined`.
    pub fn get(&self, key: &str) -> Option<&serde_json::Value> {
        self.0.get(key)
    }

    /// `key in o`.
    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// `delete o[key]`: the other keys keep their order.
    pub fn delete(&mut self, key: &str) -> Option<serde_json::Value> {
        self.0.shift_remove(key)
    }

    /// `Object.keys(o)`, in JavaScript order.
    pub fn keys(&self) -> Vec<String> {
        self.entries().into_iter().map(|(k, _)| k).collect()
    }

    /// `Object.entries(o)`, in JavaScript order.
    pub fn entries(&self) -> Vec<(String, serde_json::Value)> {
        js_key_order(self.0.clone()).into_iter().collect()
    }

    /// The number of keys.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the object has no keys.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl serde::Serialize for Object {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in self.entries() {
            map.serialize_entry(&key, &value)?;
        }
        map.end()
    }
}

// ----------------------------------------------------------------- NumKey

/// A key of a `Map<number, T>` (`IndexMap<js::NumKey, T>`), compared as
/// `Map` compares keys (SameValueZero): `-0` and `+0` are one key (`+0`,
/// as `m.set(-0, v)` stores it), every `NaN` is one key, and every other
/// number is its own key, integers past 2^53 included (nothing is rounded
/// to an integer type). Make one with `js::NumKey::new(n)` (or `n.into()`)
/// and read the number back with `.value()`; the map keeps insertion order,
/// as `Map` does (`shift_remove` for `m.delete(k)`). In JSON a key is
/// written as `String(n)`.
#[derive(Debug, Clone, Copy)]
pub struct NumKey(f64);

impl NumKey {
    /// The key of `n`: `-0` becomes `+0`, any `NaN` the one `NaN`.
    pub fn new(n: f64) -> NumKey {
        if n == 0.0 {
            NumKey(0.0)
        } else if n.is_nan() {
            NumKey(f64::NAN)
        } else {
            NumKey(n)
        }
    }

    /// The number (`+0` for a key made from `-0`).
    pub fn value(self) -> f64 {
        self.0
    }
}

impl From<f64> for NumKey {
    fn from(n: f64) -> NumKey {
        NumKey::new(n)
    }
}

// `new` leaves one bit pattern per SameValueZero class, so equal bits are
// equal keys.
impl PartialEq for NumKey {
    fn eq(&self, other: &NumKey) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for NumKey {}

impl std::hash::Hash for NumKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

impl serde::Serialize for NumKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&number_to_string(self.0))
    }
}

// ------------------------------------------------------------------- Date

const MS_PER_DAY: f64 = 86_400_000.0;

/// A JavaScript `Date` for UTC work: the time value in milliseconds since
/// 1970-01-01T00:00:00Z, `NaN` when invalid (`Invalid Date`). Only the UTC
/// functions are here; the local-time ones (`getFullYear`, `getHours`,
/// `getTimezoneOffset`, `toString`, the `Date(y, m, ...)` constructor) and
/// the current time are outside v1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Date(f64);

impl Date {
    /// `new Date(ms)`: TimeClip, so a value outside ±8.64e15 ms or not
    /// finite is `NaN`, and a fraction is cut toward zero.
    pub fn from_ms(ms: f64) -> Date {
        Date(time_clip(ms))
    }

    /// `d.getTime()` (also `d.valueOf()`, `+d`).
    pub fn get_time(&self) -> f64 {
        self.0
    }

    /// `d.getUTCFullYear()`.
    pub fn get_utc_full_year(&self) -> f64 {
        self.civil().map_or(f64::NAN, |(y, _, _)| y as f64)
    }

    /// `d.getUTCMonth()`: 0 is January.
    pub fn get_utc_month(&self) -> f64 {
        self.civil().map_or(f64::NAN, |(_, m, _)| (m - 1) as f64)
    }

    /// `d.getUTCDate()`: the day of the month, from 1.
    pub fn get_utc_date(&self) -> f64 {
        self.civil().map_or(f64::NAN, |(_, _, d)| d as f64)
    }

    /// `d.getUTCDay()`: 0 is Sunday.
    pub fn get_utc_day(&self) -> f64 {
        ((self.0 / MS_PER_DAY).floor() + 4.0).rem_euclid(7.0) + 0.0
    }

    /// `d.getUTCHours()`.
    pub fn get_utc_hours(&self) -> f64 {
        (self.0 / 3_600_000.0).floor().rem_euclid(24.0) + 0.0
    }

    /// `d.getUTCMinutes()`.
    pub fn get_utc_minutes(&self) -> f64 {
        (self.0 / 60_000.0).floor().rem_euclid(60.0) + 0.0
    }

    /// `d.getUTCSeconds()`.
    pub fn get_utc_seconds(&self) -> f64 {
        (self.0 / 1000.0).floor().rem_euclid(60.0) + 0.0
    }

    /// `d.getUTCMilliseconds()`.
    pub fn get_utc_milliseconds(&self) -> f64 {
        self.0.rem_euclid(1000.0) + 0.0
    }

    /// `d.toISOString()` (also `JSON.stringify` of a date):
    /// `2024-01-05T00:00:00.000Z`, years outside 0..=9999 as `+010000` or
    /// `-000001`. An invalid date throws `RangeError: Invalid time value`.
    pub fn to_iso_string(self) -> Result<String, JsError> {
        let Some((y, m, d)) = self.civil() else {
            return Err(JsError::new("RangeError", "Invalid time value"));
        };
        let year = if (0..=9999).contains(&y) {
            format!("{y:04}")
        } else {
            format!("{}{:06}", if y < 0 { '-' } else { '+' }, y.unsigned_abs())
        };
        Ok(format!(
            "{year}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
            self.get_utc_hours() as i64,
            self.get_utc_minutes() as i64,
            self.get_utc_seconds() as i64,
            self.get_utc_milliseconds() as i64
        ))
    }

    /// The year, month (1..=12) and day of a valid date.
    fn civil(&self) -> Option<(i64, i64, i64)> {
        if self.0.is_nan() {
            return None;
        }
        Some(civil_from_days((self.0 / MS_PER_DAY).floor() as i64))
    }
}

/// `Date.UTC(year, month, day, hours, minutes, seconds, ms)`, every
/// argument given (JavaScript's defaults are `month` 0, `day` 1, the rest
/// 0): the time value, `NaN` when an argument is not finite or the date is
/// outside the range. A year from 0 to 99 means 1900 to 1999; fractions
/// are cut toward zero; months and days past their end carry over
/// (`Date.UTC(2024, 12, 1)` is 2025-01-01).
pub fn date_utc(
    year: f64,
    month: f64,
    day: f64,
    hours: f64,
    minutes: f64,
    seconds: f64,
    ms: f64,
) -> f64 {
    let y = year.trunc();
    let year = if (0.0..=99.0).contains(&y) {
        1900.0 + y
    } else {
        year
    };
    time_clip(make_day(year, month, day) * MS_PER_DAY + make_time(hours, minutes, seconds, ms))
}

/// `Date.parse(text)`; `new Date(text)` is
/// `js::Date::from_ms(js::date_parse(text))`. Reads what Node reads (ISO
/// dates, `Fri, 05 Jan 2024 10:00:00 GMT`, ...); text Node cannot read is
/// `NaN`, an invalid date. Text that names no time zone (`2024-01-05T10:00`,
/// `Jan 5 2024`; a date alone such as `2024-01-05` is UTC) needs the local
/// one and stops the program with a message.
pub fn date_parse(text: &str) -> f64 {
    let Some(parts) = DateReader::new(text).read() else {
        return f64::NAN;
    };
    let [y, m, d, h, mi, s, ms] = parts.fields.map(|v| v as f64);
    let local = make_day(y, m, d) * MS_PER_DAY + make_time(h, mi, s, ms);
    match parts.offset {
        Some(seconds) => time_clip(local - seconds as f64 * 1000.0),
        // No zone is 16 hours from UTC: beyond that it is out of range in all.
        None if local.is_nan() || local.abs() >= 8.64e15 + 16.0 * 3_600_000.0 => f64::NAN,
        None => outside_v1(&format!(
            "a date without a time zone, which needs the local one ({text:?}),"
        )),
    }
}

/// What a date text says: year, month from 0, day, hours, minutes, seconds,
/// milliseconds, and the offset from UTC in seconds when it names one.
struct DateParts {
    fields: [i64; 7],
    offset: Option<i64>,
}

#[derive(Clone, Copy, PartialEq)]
enum DateWord {
    Month(i64),
    /// Hours from UTC.
    Zone(i64),
    /// `am` is 0, `pm` 12.
    HalfDay(i64),
    /// The `T` of an ISO date and time.
    T,
    Other,
}

#[derive(Clone, Copy, PartialEq)]
enum DateToken {
    End,
    Space,
    Unknown,
    /// One of `:-+.)`.
    Symbol(char),
    /// The value (nine digits at most) and the number of digits.
    Number(i64, usize),
    /// A word and its length.
    Word(DateWord, usize),
}

/// V8's date reader (`src/date/dateparser*`), step for step: first the ISO
/// form, then from where that ended the old forms (`Jan 5 2024 10:00 GMT`),
/// so the same texts are dates and the same ones are not.
struct DateReader {
    text: Vec<u16>,
    at: usize,
    next: DateToken,
    day: Vec<i64>,
    named_month: Option<i64>,
    iso: bool,
    time: Vec<i64>,
    half_day: Option<i64>,
    sign: Option<i64>,
    zone_hour: Option<i64>,
    zone_minute: Option<i64>,
}

impl DateReader {
    fn new(text: &str) -> DateReader {
        let mut reader = DateReader {
            text: text.encode_utf16().collect(),
            at: 0,
            next: DateToken::End,
            day: Vec::new(),
            named_month: None,
            iso: false,
            time: Vec::new(),
            half_day: None,
            sign: None,
            zone_hour: None,
            zone_minute: None,
        };
        reader.next = reader.scan();
        reader
    }

    /// The code unit at the reading position, 0 at the end (and a NUL in
    /// the text ends it, as in V8).
    fn unit(&self) -> u16 {
        self.text.get(self.at).copied().unwrap_or(0)
    }

    fn scan(&mut self) -> DateToken {
        let char_of = |unit: u16| char::from_u32(unit.into()).unwrap_or('\u{fffd}');
        // In a word: from `A` on, white space apart (V8 counts U+2028 and
        // U+2029 as line ends, not as white space, here).
        let in_word = |unit: u16| {
            unit >= 0x41 && (!is_space(char_of(unit)) || matches!(unit, 0x2028 | 0x2029))
        };
        let start = self.at;
        let c = char_of(self.unit());
        if c == '\0' {
            return DateToken::End;
        }
        if c.is_ascii_digit() {
            let (mut value, mut taken) = (0, 0);
            while let Some(d) = char_of(self.unit()).to_digit(10) {
                if (value > 0 || d > 0) && taken < 9 {
                    value = value * 10 + i64::from(d);
                    taken += 1;
                }
                self.at += 1;
            }
            return DateToken::Number(value, self.at - start);
        }
        if in_word(self.unit()) {
            while in_word(self.unit()) {
                self.at += 1;
            }
            return DateToken::Word(date_word(&self.text[start..self.at]), self.at - start);
        }
        self.at += 1;
        match c {
            ':' | '-' | '+' | '.' | ')' => DateToken::Symbol(c),
            '(' => {
                let mut open = 1;
                while open > 0 && self.unit() != 0 {
                    match char_of(self.unit()) {
                        '(' => open += 1,
                        ')' => open -= 1,
                        _ => {}
                    }
                    self.at += 1;
                }
                DateToken::Unknown
            }
            c if is_space(c) => DateToken::Space,
            _ => DateToken::Unknown,
        }
    }

    fn take(&mut self) -> DateToken {
        let token = self.next;
        self.next = self.scan();
        token
    }

    fn skip(&mut self, symbol: char) -> bool {
        let found = self.next == DateToken::Symbol(symbol);
        if found {
            self.take();
        }
        found
    }

    /// Takes a number written with `length` digits, from `low` to `high`.
    fn number(&mut self, length: usize, low: i64, high: i64) -> Option<i64> {
        match self.next {
            DateToken::Number(n, l) if l == length && (low..=high).contains(&n) => {
                self.take();
                Some(n)
            }
            _ => None,
        }
    }

    /// The ISO form. `Some(token)` is where the old forms go on (the end
    /// when it was read whole), `None` a text that is no date.
    fn read_iso(&mut self) -> Option<DateToken> {
        if let DateToken::Symbol(sign @ ('+' | '-')) = self.next {
            let token = self.take();
            let Some(year) = self.number(6, 0, 999_999) else {
                return Some(token);
            };
            if sign == '-' && year == 0 {
                return Some(token);
            }
            self.day.push(if sign == '-' { -year } else { year });
        } else if let Some(year) = self.number(4, 0, 9999) {
            self.day.push(year);
        } else {
            return Some(self.take());
        }
        for high in [12, 31] {
            if !self.skip('-') {
                break;
            }
            let Some(n) = self.number(2, 1, high) else {
                return Some(self.take());
            };
            self.day.push(n);
        }
        if matches!(self.next, DateToken::Word(DateWord::T, _)) {
            self.take();
            self.read_iso_time()?;
            if self.next != DateToken::End {
                return None;
            }
        } else if self.next != DateToken::End {
            return Some(self.take());
        }
        if self.zone_hour.is_none() && self.time.is_empty() {
            // A date alone is UTC.
            self.set_zone(0);
        }
        self.iso = true;
        Some(DateToken::End)
    }

    /// `HH:mm[:ss[.sss]][Z|(+|-)hh[:]mm]`.
    fn read_iso_time(&mut self) -> Option<()> {
        let hour = self.number(2, 0, 24)?;
        // 24:00 is the end of the day; nothing else starts with 24.
        let last = if hour == 24 { 0 } else { 59 };
        self.time.push(hour);
        if !self.skip(':') {
            return None;
        }
        let minute = self.number(2, 0, last)?;
        self.time.push(minute);
        if self.skip(':') {
            let second = self.number(2, 0, last)?;
            self.time.push(second);
            if self.skip('.') {
                match self.next {
                    DateToken::Number(n, length) if hour < 24 || n == 0 => {
                        self.take();
                        self.time.push(milliseconds(n, length));
                    }
                    _ => return None,
                }
            }
        }
        if self.next == DateToken::Word(DateWord::Zone(0), 1) {
            self.take();
            self.set_zone(0);
        } else if let DateToken::Symbol(sign @ ('+' | '-')) = self.next {
            self.take();
            self.sign = Some(if sign == '+' { 1 } else { -1 });
            let (hour, minute) = if let Some(both) = self.number(4, 0, 2359) {
                (both / 100, both % 100)
            } else {
                let hour = self.number(2, 0, 23)?;
                if !self.skip(':') {
                    return None;
                }
                (hour, self.number(2, 0, 59)?)
            };
            if minute > 59 {
                return None;
            }
            self.zone_hour = Some(hour);
            self.zone_minute = Some(minute);
        }
        Some(())
    }

    fn set_zone(&mut self, hours: i64) {
        self.sign = Some(if hours < 0 { -1 } else { 1 });
        self.zone_hour = Some(hours.abs());
        self.zone_minute = Some(0);
    }

    /// Whether `n` can be the next part of a time that has begun.
    fn time_goes_on(&self, n: i64) -> bool {
        match self.time.len() {
            1 | 2 => (0..=59).contains(&n),
            3 => (0..=999).contains(&n),
            _ => false,
        }
    }

    /// The last part of a time: the rest is 0.
    fn end_time(&mut self, n: i64) {
        self.time.push(n);
        self.time.resize(4, 0);
    }

    fn read(mut self) -> Option<DateParts> {
        let mut token = self.read_iso()?;
        let mut number_read = !self.day.is_empty();
        while token != DateToken::End {
            match token {
                DateToken::Number(n, _) => {
                    number_read = true;
                    self.read_old_number(n)?;
                }
                DateToken::Word(DateWord::HalfDay(hours), _) if !self.time.is_empty() => {
                    self.half_day = Some(hours);
                }
                DateToken::Word(DateWord::Month(month), _) => {
                    self.named_month = Some(month);
                    self.skip('-');
                }
                DateToken::Word(DateWord::Zone(hours), _) if number_read => self.set_zone(hours),
                // Other words only stand before the first number, and not
                // right before it.
                DateToken::Word(..) => {
                    if number_read || matches!(self.next, DateToken::Number(..)) {
                        return None;
                    }
                }
                DateToken::Symbol(sign @ ('+' | '-'))
                    if !self.time.is_empty()
                        || (self.zone_hour == Some(0) && self.zone_minute == Some(0)) =>
                {
                    number_read = true;
                    self.read_old_offset(sign)?;
                }
                DateToken::Symbol('+' | '-' | ')') if number_read => return None,
                _ => {}
            }
            token = self.take();
        }
        self.finish()
    }

    fn read_old_number(&mut self, n: i64) -> Option<()> {
        if self.skip(':') {
            if self.skip(':') {
                // `10::30` has no minutes.
                if !self.time.is_empty() {
                    return None;
                }
                self.time.extend([n, 0]);
            } else {
                if self.time.len() == 4 {
                    return None;
                }
                self.time.push(n);
                self.skip('.');
            }
            return Some(());
        }
        let point = self.skip('.');
        if point && self.time_goes_on(n) {
            let DateToken::Number(ms, length) = self.next else {
                return None;
            };
            self.take();
            self.time.push(n);
            // V8 puts the milliseconds in the next place, whichever it is.
            if self.time.len() < 4 {
                self.end_time(milliseconds(ms, length));
            }
        } else if self.zone_hour.is_some() && self.zone_minute.is_none() && (0..=59).contains(&n) {
            self.zone_minute = Some(n);
        } else if self.time_goes_on(n) {
            self.end_time(n);
            match self.next {
                DateToken::End
                | DateToken::Space
                | DateToken::Symbol('+' | '-')
                | DateToken::Word(DateWord::Zone(0), 1) => {}
                _ => return None,
            }
        } else {
            if self.day.len() == 3 {
                return None;
            }
            self.day.push(n);
            self.skip('-');
        }
        Some(())
    }

    /// `+hhmm`, `+hh` or `+hh:` after a time or `GMT`.
    fn read_old_offset(&mut self, sign: char) -> Option<()> {
        self.sign = Some(if sign == '+' { 1 } else { -1 });
        let (n, length) = match self.next {
            DateToken::Number(n, length) => {
                self.take();
                (n, length)
            }
            _ => (0, 0),
        };
        let (hour, minute) = match length {
            _ if self.next == DateToken::Symbol(':') => (n, None),
            1 | 2 => (n, Some(0)),
            3 | 4 => (n / 100, Some(n % 100)),
            _ => return None,
        };
        self.zone_hour = Some(hour);
        self.zone_minute = minute;
        Some(())
    }

    fn finish(mut self) -> Option<DateParts> {
        if self.day.is_empty() {
            return None;
        }
        self.day.resize(3, 1);
        let [a, b, c] = [self.day[0], self.day[1], self.day[2]];
        let is_day = |n: i64| (1..=31).contains(&n);
        let (mut year, month, day) = match self.named_month {
            None if self.iso || !is_day(a) => (a, b, c),
            None => (c, a, b),
            Some(month) if !is_day(a) => (a, month, b),
            Some(month) => (b, month, a),
        };
        if !self.iso {
            year += match year {
                0..=49 => 2000,
                50..=99 => 1900,
                _ => 0,
            };
        }
        if !(1..=12).contains(&month) || !is_day(day) {
            return None;
        }
        self.time.resize(4, 0);
        let [mut h, mi, s, ms] = [self.time[0], self.time[1], self.time[2], self.time[3]];
        if let Some(half_day) = self.half_day {
            if !(0..=12).contains(&h) {
                return None;
            }
            h = h % 12 + half_day;
        }
        let in_day = (0..=23).contains(&h)
            && (0..=59).contains(&mi)
            && (0..=59).contains(&s)
            && (0..=999).contains(&ms);
        if !in_day && (h, mi, s, ms) != (24, 0, 0, 0) {
            return None;
        }
        let offset = match self.sign {
            None => None,
            Some(sign) => {
                let hours = self.zone_hour.unwrap_or(0) as u32;
                let minutes = self.zone_minute.unwrap_or(0) as u32;
                // V8 counts in 32 bits.
                let seconds = hours
                    .wrapping_mul(3600)
                    .wrapping_add(minutes.wrapping_mul(60));
                Some(sign * i64::from(i32::try_from(seconds).ok()?))
            }
        };
        Some(DateParts {
            fields: [year, month - 1, day, h, mi, s, ms],
            offset,
        })
    }
}

/// The word V8 reads `units` as: by its first three letters, a longer word
/// only as a month (`January`).
fn date_word(units: &[u16]) -> DateWord {
    let mut start = [0u8; 3];
    for (to, unit) in start.iter_mut().zip(units) {
        *to = u8::try_from(*unit).map_or(0xff, |b| b.to_ascii_lowercase());
    }
    const MONTHS: [&[u8; 3]; 12] = [
        b"jan", b"feb", b"mar", b"apr", b"may", b"jun", b"jul", b"aug", b"sep", b"oct", b"nov",
        b"dec",
    ];
    if let Some(month) = MONTHS.iter().position(|m| **m == start) {
        return DateWord::Month(month as i64 + 1);
    }
    if units.len() > 3 {
        return DateWord::Other;
    }
    match &start {
        b"am\0" => DateWord::HalfDay(0),
        b"pm\0" => DateWord::HalfDay(12),
        b"ut\0" | b"utc" | b"z\0\0" | b"gmt" => DateWord::Zone(0),
        b"cdt" | b"est" => DateWord::Zone(-5),
        b"cst" | b"mdt" => DateWord::Zone(-6),
        b"edt" => DateWord::Zone(-4),
        b"mst" | b"pdt" => DateWord::Zone(-7),
        b"pst" => DateWord::Zone(-8),
        b"t\0\0" => DateWord::T,
        _ => DateWord::Other,
    }
}

/// The first three digits of a fraction of `length` digits read as `n`.
fn milliseconds(n: i64, length: usize) -> i64 {
    match length {
        1 => n * 100,
        2 => n * 10,
        // Nine digits are read at most.
        _ => n / 10i64.pow(length.min(9) as u32 - 3),
    }
}

/// ECMAScript TimeClip.
fn time_clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > 8.64e15 {
        return f64::NAN;
    }
    t.trunc() + 0.0
}

/// ECMAScript MakeTime.
fn make_time(h: f64, m: f64, s: f64, ms: f64) -> f64 {
    if !(h.is_finite() && m.is_finite() && s.is_finite() && ms.is_finite()) {
        return f64::NAN;
    }
    h.trunc() * 3_600_000.0 + m.trunc() * 60_000.0 + s.trunc() * 1000.0 + ms.trunc()
}

/// ECMAScript MakeDay, with V8's limits on the year and month.
fn make_day(year: f64, month: f64, date: f64) -> f64 {
    if !(year.is_finite() && month.is_finite() && date.is_finite()) {
        return f64::NAN;
    }
    let (y, m, dt) = (year.trunc(), month.trunc(), date.trunc());
    if !((-1_000_000.0..=1_000_000.0).contains(&y) && (-10_000_000.0..=10_000_000.0).contains(&m)) {
        return f64::NAN;
    }
    let ym = y + (m / 12.0).floor();
    let mn = m.rem_euclid(12.0);
    days_from_civil(ym as i64, mn as i64 + 1, 1) as f64 + dt - 1.0
}

/// Days since 1970-01-01 of a proleptic Gregorian date (month 1..=12).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The year, month (1..=12) and day of a day number since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// An `io::Error` worded like Node's for the common codes (`ENOENT: no
/// such file or directory, open 'x'`); `e.to_string()` is the message.
/// A folder fails a read at `read` and a write at `open` in Node.
fn node_io_error(e: std::io::Error, path: &str, syscall: &str) -> std::io::Error {
    use std::io::ErrorKind;
    let (code, text) = match e.kind() {
        ErrorKind::NotFound => ("ENOENT", "no such file or directory"),
        ErrorKind::PermissionDenied => ("EACCES", "permission denied"),
        ErrorKind::AlreadyExists => ("EEXIST", "file already exists"),
        ErrorKind::NotADirectory => ("ENOTDIR", "not a directory"),
        ErrorKind::IsADirectory => ("EISDIR", "illegal operation on a directory"),
        _ => return e,
    };
    std::io::Error::new(e.kind(), format!("{code}: {text}, {syscall} '{path}'"))
}

// ----------------------------------------------------------------- errors

/// A runtime error: JavaScript `Error`, `TypeError`, `SyntaxError`, or a
/// failed system call.
#[derive(Debug, Clone, PartialEq)]
pub struct JsError {
    pub name: String,
    pub message: String,
}

impl JsError {
    pub fn new(name: &str, message: &str) -> JsError {
        JsError {
            name: name.to_string(),
            message: message.to_string(),
        }
    }
}

impl std::fmt::Display for JsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.message)
    }
}

// ------------------------------------------------------------------- path

/// The parts of a path without `.` and empty ones, and without `x/..`: what
/// is left of `..` at the start stays only where `above_root` allows it.
fn normal_parts(path: &str, above_root: bool) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => match parts.last() {
                Some(&last) if last != ".." => {
                    parts.pop();
                }
                _ if above_root => parts.push(part),
                _ => {}
            },
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// `path.join(...parts)` of `node:path` (`path_join(&["a", "../b"])` is
/// `"b"`). Use this and the other `path_` functions for `node:path`, not
/// `std::path`: `Path::join` keeps `..` and drops the first part before an
/// absolute one. `path.sep` is `"/"`, `path.delimiter` is `":"`, and
/// `path.posix` is `path`.
pub fn path_join(parts: &[&str]) -> String {
    let given: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    path_normalize(&given.join("/"))
}

/// `path.normalize(path)`.
pub fn path_normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let absolute = path.starts_with('/');
    let mut text = normal_parts(path, !absolute);
    if text.is_empty() {
        if absolute {
            return "/".to_string();
        }
        text.push('.');
    }
    if path.ends_with('/') {
        text.push('/');
    }
    if absolute {
        text.insert(0, '/');
    }
    text
}

/// `path.resolve(...parts)`: an absolute path, from `process.cwd()` when no
/// part is absolute.
pub fn path_resolve(parts: &[&str]) -> String {
    path_resolve_from(cwd, parts)
}

pub(crate) fn path_resolve_from(cwd: impl Fn() -> String, parts: &[&str]) -> String {
    let mut text = String::new();
    for part in parts.iter().rev().filter(|p| !p.is_empty()) {
        text = format!("{part}/{text}");
        if part.starts_with('/') {
            break;
        }
    }
    if !text.starts_with('/') {
        text = format!("{}/{text}", cwd());
    }
    format!("/{}", normal_parts(&text, false))
}

/// `path.relative(from, to)`.
pub fn path_relative(from: &str, to: &str) -> String {
    path_relative_from(cwd, from, to)
}

pub(crate) fn path_relative_from(cwd: impl Fn() -> String, from: &str, to: &str) -> String {
    let from = path_resolve_from(&cwd, &[from]);
    let to = path_resolve_from(&cwd, &[to]);
    let parts = |path: &str| -> Vec<String> {
        let named = path.split('/').filter(|p| !p.is_empty());
        named.map(str::to_string).collect()
    };
    let (from, to) = (parts(&from), parts(&to));
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = vec![".."; from.len() - same];
    out.extend(to[same..].iter().map(String::as_str));
    out.join("/")
}

/// `path.isAbsolute(path)`.
pub fn path_is_absolute(path: &str) -> bool {
    path.starts_with('/')
}

/// `path.dirname(path)`.
pub fn path_dirname(path: &str) -> String {
    let named = path.trim_end_matches('/');
    match named.rfind('/') {
        _ if path.is_empty() => ".".to_string(),
        // Only slashes, or one name below the root.
        _ if named.is_empty() => "/".to_string(),
        None => ".".to_string(),
        Some(0) => "/".to_string(),
        // `//a` is below `//`.
        Some(1) if path.starts_with('/') => "//".to_string(),
        Some(at) => path[..at].to_string(),
    }
}

/// `path.basename(path)`.
pub fn path_basename(path: &str) -> String {
    let named = path.trim_end_matches('/');
    named[named.rfind('/').map_or(0, |at| at + 1)..].to_string()
}

/// `path.basename(path, suffix)`: without `suffix` where the name ends with
/// it and is not all of it.
pub fn path_basename_without(path: &str, suffix: &str) -> String {
    let base = path_basename(path);
    if suffix.is_empty() || len(suffix) > len(path) {
        return base;
    }
    if suffix == path {
        return String::new();
    }
    if base == suffix {
        return base;
    }
    if let Some(name) = base.strip_suffix(suffix) {
        return name.to_string();
    }
    // Node keeps the slashes at the end where the name is the end of
    // `suffix`: `basename("a/b/", "xb")` is `"b/"`.
    if suffix.ends_with(&base) {
        let named = path.trim_end_matches('/').len();
        return path[named - base.len()..].to_string();
    }
    base
}

/// `path.extname(path)`: `".gz"` of `"a.tar.gz"`, `""` of `".env"`.
pub fn path_extname(path: &str) -> String {
    let base = path_basename(path);
    match base.rfind('.') {
        Some(at) if at > 0 && base != ".." => base[at..].to_string(),
        _ => String::new(),
    }
}

/// `path.parse(path)` (`ParsedPath`), and what `path.format` takes: an empty
/// field is one that is not given (`..Default::default()`).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct PathParts {
    pub root: String,
    pub dir: String,
    pub base: String,
    pub ext: String,
    pub name: String,
}

/// `path.parse(path)`.
pub fn path_parse(path: &str) -> PathParts {
    let root = if path.starts_with('/') { "/" } else { "" };
    let base = path_basename(path);
    let named = path.trim_end_matches('/');
    let dir = match named.rfind('/') {
        Some(at) if at > 0 => &path[..at],
        _ => root,
    };
    // Node finds an extension in `/..`, unlike `extname`.
    let ext = if named == "/.." {
        ".".to_string()
    } else {
        path_extname(path)
    };
    PathParts {
        root: root.to_string(),
        dir: dir.to_string(),
        name: base[..base.len() - ext.len()].to_string(),
        base,
        ext,
    }
}

/// `path.format(parts)`: `dir` goes before `root`, `base` before `name` and
/// `ext`.
pub fn path_format(parts: &PathParts) -> String {
    let base = if !parts.base.is_empty() {
        parts.base.clone()
    } else if parts.ext.is_empty() || parts.ext.starts_with('.') {
        format!("{}{}", parts.name, parts.ext)
    } else {
        format!("{}.{}", parts.name, parts.ext)
    };
    if parts.dir.is_empty() {
        format!("{}{base}", parts.root)
    } else if parts.dir == parts.root {
        format!("{}{base}", parts.dir)
    } else {
        format!("{}/{base}", parts.dir)
    }
}

// ------------------------------------------------------------ console.log

/// A value that `console.log` prints next to others or that is not a text,
/// for `format_log`. `js::Shown::from(x)` takes a text, a number, a
/// boolean, a `js::Date`, a `js::Object` and a `serde_json::Value`. The
/// note on a function gives the shape of what it prints; write the keys in
/// that order. `Task { .. }` is `js::Shown::class("Task", ..)`. A key
/// `note?: T` is left out when its value is `None`; in `T | undefined` and
/// `T | null` a `None` is `js::Shown::undefined()` or `js::Shown::null()`.
/// `any` is a value as the crate holds it there.
#[derive(Debug, Clone)]
pub struct Shown(ShownKind);

#[derive(Debug, Clone)]
enum ShownKind {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    Text(String),
    Date(Date),
    Array(Vec<Shown>),
    /// The name of the class, `None` for a plain object.
    Object(Option<String>, Vec<(String, Shown)>),
}

impl Shown {
    pub fn undefined() -> Shown {
        Shown(ShownKind::Undefined)
    }

    pub fn null() -> Shown {
        Shown(ShownKind::Null)
    }

    pub fn array(items: Vec<Shown>) -> Shown {
        Shown(ShownKind::Array(items))
    }

    pub fn object(fields: Vec<(&str, Shown)>) -> Shown {
        Shown(ShownKind::Object(None, shown_fields(fields)))
    }

    pub fn class(name: &str, fields: Vec<(&str, Shown)>) -> Shown {
        Shown(ShownKind::Object(Some(name.into()), shown_fields(fields)))
    }
}

/// The fields in JavaScript order: array indexes ascending, then the others.
fn shown_fields<K: Into<String>>(fields: Vec<(K, Shown)>) -> Vec<(String, Shown)> {
    let mut fields: Vec<(String, Shown)> = fields.into_iter().map(|(k, v)| (k.into(), v)).collect();
    let place = |key: &str| key.parse::<u64>().ok().filter(|_| is_array_index(key));
    fields.sort_by_key(|(key, _)| place(key).unwrap_or(u64::MAX));
    fields
}

impl From<&str> for Shown {
    fn from(s: &str) -> Shown {
        Shown(ShownKind::Text(s.to_string()))
    }
}

impl From<String> for Shown {
    fn from(s: String) -> Shown {
        Shown(ShownKind::Text(s))
    }
}

impl From<&String> for Shown {
    fn from(s: &String) -> Shown {
        Shown(ShownKind::Text(s.clone()))
    }
}

impl From<bool> for Shown {
    fn from(b: bool) -> Shown {
        Shown(ShownKind::Boolean(b))
    }
}

impl From<f64> for Shown {
    fn from(n: f64) -> Shown {
        Shown(ShownKind::Number(n))
    }
}

impl From<i32> for Shown {
    fn from(n: i32) -> Shown {
        Shown(ShownKind::Number(n.into()))
    }
}

impl From<u32> for Shown {
    fn from(n: u32) -> Shown {
        Shown(ShownKind::Number(n.into()))
    }
}

impl From<usize> for Shown {
    fn from(n: usize) -> Shown {
        Shown(ShownKind::Number(n as f64))
    }
}

impl From<Date> for Shown {
    fn from(date: Date) -> Shown {
        Shown(ShownKind::Date(date))
    }
}

impl From<Object> for Shown {
    fn from(object: Object) -> Shown {
        Shown::from(serde_json::Value::Object(object.0))
    }
}

impl From<serde_json::Value> for Shown {
    fn from(value: serde_json::Value) -> Shown {
        Shown(match value {
            serde_json::Value::Null => ShownKind::Null,
            serde_json::Value::Bool(b) => ShownKind::Boolean(b),
            serde_json::Value::Number(n) => ShownKind::Number(n.as_f64().unwrap_or(f64::NAN)),
            serde_json::Value::String(s) => ShownKind::Text(s),
            serde_json::Value::Array(items) => {
                ShownKind::Array(items.into_iter().map(Shown::from).collect())
            }
            serde_json::Value::Object(map) => {
                let fields = map.into_iter().map(|(k, v)| (k, Shown::from(v)));
                ShownKind::Object(None, shown_fields(fields.collect()))
            }
        })
    }
}

/// The text `console.log(a, b, ..)` prints for `values`, without the
/// newline: `js::console_log(&js::format_log(&[js::Shown::from("total"),
/// js::Shown::from(n)]))`.
pub fn format_log(values: &[Shown]) -> String {
    if let [Shown(ShownKind::Text(first)), _, ..] = values {
        let directive = |pair: &[u8]| pair[0] == b'%' && b"sdifjoOc%".contains(&pair[1]);
        if first.as_bytes().windows(2).any(directive) {
            outside_v1(&format!("console.log with the format {first:?}"));
        }
    }
    let shown = values.iter().map(|value| match &value.0 {
        ShownKind::Text(s) => s.clone(),
        _ => Inspector::default().value(value, 0),
    });
    shown.collect::<Vec<_>>().join(" ")
}

/// How deep `console.log` shows what is in a value.
const SHOWN_DEPTH: usize = 2;
/// How many items of an array it shows.
const SHOWN_ITEMS: usize = 100;
/// The columns it keeps a value within.
const SHOWN_COLUMNS: usize = 80;

/// `util.inspect` of Node with the options of `console.log`.
#[derive(Default)]
struct Inspector {
    indent: usize,
    /// The level of the last array or object entered.
    current: usize,
}

impl Inspector {
    fn value(&mut self, value: &Shown, level: usize) -> String {
        let (open, close, name, count) = match &value.0 {
            ShownKind::Undefined => return "undefined".to_string(),
            ShownKind::Null => return "null".to_string(),
            ShownKind::Boolean(b) => return b.to_string(),
            ShownKind::Number(n) if *n == 0.0 && n.is_sign_negative() => return "-0".to_string(),
            ShownKind::Number(n) => return number_to_string(*n),
            ShownKind::Text(s) => return self.text(s),
            ShownKind::Date(date) => {
                let text = date.to_iso_string();
                return text.unwrap_or_else(|_| "Invalid Date".to_string());
            }
            ShownKind::Array(items) => ("[".to_string(), "]", "Array", items.len()),
            ShownKind::Object(None, fields) => ("{".to_string(), "}", "Object", fields.len()),
            ShownKind::Object(Some(name), fields) => {
                (format!("{name} {{"), "}", name.as_str(), fields.len())
            }
        };
        if count == 0 {
            return format!("{open}{close}");
        }
        if level > SHOWN_DEPTH {
            return format!("[{name}]");
        }
        let level = level + 1;
        self.current = level;
        self.indent += 2;
        let mut out: Vec<String> = Vec::new();
        match &value.0 {
            ShownKind::Array(items) => {
                out.extend(
                    items
                        .iter()
                        .take(SHOWN_ITEMS)
                        .map(|item| self.value(item, level)),
                );
                if count > SHOWN_ITEMS {
                    let more = count - SHOWN_ITEMS;
                    out.push(format!(
                        "... {more} more item{}",
                        if more > 1 { "s" } else { "" }
                    ));
                }
            }
            ShownKind::Object(_, fields) => out.extend(
                fields
                    .iter()
                    .map(|(key, item)| format!("{}: {}", shown_key(key), self.value(item, level))),
            ),
            _ => {}
        }
        self.indent -= 2;
        let entries = out.len();
        if let (ShownKind::Array(items), 7..) = (&value.0, entries) {
            out = self.grouped(out, items);
        }
        // Up to three levels go on one line when they fit.
        if self.current - level < 3 && entries == out.len() {
            let texts: usize = out.iter().map(|s| len(s)).sum();
            let columns = texts + out.len() * 2 + self.indent + len(&open) + 10;
            if columns <= SHOWN_COLUMNS && !out.iter().any(|s| s.contains('\n')) {
                return format!("{open} {} {close}", out.join(", "));
            }
        }
        let line = format!("\n{}", " ".repeat(self.indent));
        format!(
            "{open}{line}  {}{line}{close}",
            out.join(&format!(",{line}  "))
        )
    }

    /// A text inside a value: quoted, and a long one of many lines in parts.
    fn text(&self, s: &str) -> String {
        let units = len(s);
        if units > 10_000 {
            outside_v1("a text of more than 10000 characters in a printed value");
        }
        if units <= 16 || units + self.indent + 4 <= SHOWN_COLUMNS {
            return shown_text(s);
        }
        let parts: Vec<String> = s.split_inclusive('\n').map(shown_text).collect();
        parts.join(&format!(" +\n{}", " ".repeat(self.indent + 2)))
    }

    /// The more than 6 entries `out` of an array in columns
    /// (`groupArrayElements` of Node), when they are short enough.
    fn grouped(&self, out: Vec<String>, items: &[Shown]) -> Vec<String> {
        // Not the line that says how many more there are.
        let shown = items.len().min(SHOWN_ITEMS);
        let widths: Vec<usize> = out[..shown].iter().map(|s| columns_of(s)).collect();
        let total: usize = widths.iter().map(|w| w + 2).sum();
        let widest = widths.iter().max().map_or(2, |w| w + 2);
        let is_short = total as f64 / widest as f64 > 5.0 || widest <= 8;
        if widest * 3 + self.indent >= SHOWN_COLUMNS || !is_short {
            return out;
        }
        let bias = (widest as f64 - total as f64 / out.len() as f64).sqrt();
        let biased = (widest as f64 - 3.0 - bias).max(1.0);
        let columns = ((2.5 * biased * shown as f64).sqrt() / biased).round() as usize;
        let columns = columns.min((SHOWN_COLUMNS - self.indent) / widest).min(12);
        if columns <= 1 {
            return out;
        }
        let column = |i: usize| widths.iter().skip(i).step_by(columns).max().copied();
        let column: Vec<usize> = (0..columns).filter_map(column).collect();
        let is_number = |item: &Shown| matches!(item.0, ShownKind::Number(_));
        let numbers = items.iter().take(out.len()).all(is_number);
        let mut lines: Vec<String> = Vec::new();
        for (row, entries) in out[..shown].chunks(columns).enumerate() {
            let mut line = String::new();
            for (i, entry) in entries.iter().enumerate() {
                let pad = " ".repeat(column[i] - widths[row * columns + i]);
                let is_last = i + 1 == entries.len();
                let comma = if is_last { "" } else { ", " };
                line.push_str(&match (numbers, is_last) {
                    (true, _) => format!("{pad}{entry}{comma}"),
                    (false, true) => entry.clone(),
                    (false, false) => format!("{entry}{comma}{pad}"),
                });
            }
            lines.push(line);
        }
        lines.extend_from_slice(&out[shown..]);
        lines
    }
}

fn shown_key(key: &str) -> String {
    let plain = |(i, c): (usize, char)| {
        c.is_ascii_alphabetic() || c == '_' || (i > 0 && c.is_ascii_digit())
    };
    if key == "__proto__" {
        "['__proto__']".to_string()
    } else if !key.is_empty() && key.chars().enumerate().all(plain) {
        key.to_string()
    } else {
        shown_text(key)
    }
}

/// A text in the quotes that need the fewest escapes.
fn shown_text(s: &str) -> String {
    let quote = if !s.contains('\'') {
        '\''
    } else if !s.contains('"') {
        '"'
    } else if !s.contains('`') && !s.contains("${") {
        '`'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' if quote == '\'' => out.push_str("\\'"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' => {
                out.push_str(&format!("\\x{:02X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// The columns of a text on the terminal, as Node counts them.
fn columns_of(s: &str) -> usize {
    let of = |c: char| match c as u32 {
        // Between the lines of an object in the array.
        0x0a => 0,
        0x20..=0x2ff => 1,
        0x300..=0x36f | 0x483..=0x489 | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2064 => 0,
        0x2066..=0x206f | 0x20d0..=0x20f0 | 0xfe00..=0xfe0f => 0,
        n if WIDE.iter().any(|&(from, to)| (from..=to).contains(&n)) => 2,
        0x300..=0x52f | 0x1e00..=0x2bff | 0x2e80..=0x3098 | 0x309b..=0xa4cf => 1,
        0xfe30..=0xfe6f | 0xff00..=0xffef | 0x1f000..=0x1faff => 1,
        n => outside_v1(&format!("a printed array with the character U+{n:04X}")),
    };
    s.chars().map(of).sum()
}

/// The characters of two columns, of the ones `columns_of` knows.
#[rustfmt::skip]
const WIDE: &[(u32, u32)] = &[
    (0x231a, 0x231b), (0x2329, 0x232a), (0x23e9, 0x23ec), (0x23f0, 0x23f0), (0x23f3, 0x23f3),
    (0x25fd, 0x25fe), (0x2614, 0x2615), (0x2630, 0x2637), (0x2648, 0x2653), (0x267f, 0x267f),
    (0x268a, 0x268f), (0x2693, 0x2693), (0x26a1, 0x26a1), (0x26aa, 0x26ab), (0x26bd, 0x26be),
    (0x26c4, 0x26c5), (0x26ce, 0x26ce), (0x26d4, 0x26d4), (0x26ea, 0x26ea), (0x26f2, 0x26f3),
    (0x26f5, 0x26f5), (0x26fa, 0x26fa), (0x26fd, 0x26fd), (0x2705, 0x2705), (0x270a, 0x270b),
    (0x2728, 0x2728), (0x274c, 0x274c), (0x274e, 0x274e), (0x2753, 0x2755), (0x2757, 0x2757),
    (0x2795, 0x2797), (0x27b0, 0x27b0), (0x27bf, 0x27bf), (0x2b1b, 0x2b1c), (0x2b50, 0x2b50),
    (0x2b55, 0x2b55), (0x2e80, 0x2e99), (0x2e9b, 0x2ef3), (0x2f00, 0x2fd5), (0x2ff0, 0x303e),
    (0x3041, 0x3096), (0x309b, 0x30ff), (0x3105, 0x312f), (0x3131, 0x318e), (0x3190, 0x31e5),
    (0x31ef, 0x321e), (0x3220, 0x3247), (0x3250, 0xa48c), (0xa490, 0xa4c6), (0xac00, 0xd7a3),
    (0xf900, 0xfaff), (0xfe30, 0xfe52), (0xfe54, 0xfe66), (0xfe68, 0xfe6b), (0xff01, 0xff60),
    (0xffe0, 0xffe6), (0x1f004, 0x1f004), (0x1f0cf, 0x1f0cf), (0x1f18e, 0x1f18e),
    (0x1f191, 0x1f19a), (0x1f1e6, 0x1f202), (0x1f210, 0x1f23b), (0x1f240, 0x1f248),
    (0x1f250, 0x1f251), (0x1f260, 0x1f265), (0x1f300, 0x1f320), (0x1f32d, 0x1f335),
    (0x1f337, 0x1f37c), (0x1f37e, 0x1f393), (0x1f3a0, 0x1f3ca), (0x1f3cf, 0x1f3d3),
    (0x1f3e0, 0x1f3f0), (0x1f3f4, 0x1f3f4), (0x1f3f8, 0x1f43e), (0x1f440, 0x1f440),
    (0x1f442, 0x1f4fc), (0x1f4ff, 0x1f53d), (0x1f54b, 0x1f54e), (0x1f550, 0x1f567),
    (0x1f57a, 0x1f57a), (0x1f595, 0x1f596), (0x1f5a4, 0x1f5a4), (0x1f5fb, 0x1f64f),
    (0x1f680, 0x1f6c5), (0x1f6cc, 0x1f6cc), (0x1f6d0, 0x1f6d2), (0x1f6d5, 0x1f6d8),
    (0x1f6dc, 0x1f6df), (0x1f6eb, 0x1f6ec), (0x1f6f4, 0x1f6fc), (0x1f7e0, 0x1f7eb),
    (0x1f7f0, 0x1f7f0), (0x1f90c, 0x1f93a), (0x1f93c, 0x1f945), (0x1f947, 0x1f9ff),
    (0x1fa70, 0x1fa7c), (0x1fa80, 0x1fa8a), (0x1fa8e, 0x1fac6), (0x1fac8, 0x1fac8),
    (0x1facd, 0x1fadc), (0x1fadf, 0x1faea), (0x1faef, 0x1faf8), (0x20000, 0x2fffd),
    (0x30000, 0x3fffd),
];

// ---------------------------------------------------------------- process

static EXIT_CODE: AtomicI32 = AtomicI32::new(0);

// The entry file's name. Not public: the prompt shows the public items only.
static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

// `src/main.rs` calls it first when the entry file is not `main.ts`.
pub(crate) fn set_script(name: &str) {
    let _ = SCRIPT.set(name.to_string());
}

/// `process.argv`: `["node", "<script>", ...arguments]`, so `.slice(2)` is
/// the arguments as in Node. Arguments that are not UTF-8 are converted
/// lossily.
pub fn argv() -> Vec<String> {
    let script = SCRIPT.get().map_or("main.ts", String::as_str);
    let mut all = vec!["node".to_string(), script.to_string()];
    all.extend(
        std::env::args_os()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned()),
    );
    all
}

/// `process.cwd()`.
pub fn cwd() -> String {
    match std::env::current_dir() {
        Ok(dir) => dir.to_string_lossy().into_owned(),
        Err(_) => outside_v1("process.cwd() in a folder that is gone"),
    }
}

/// `os.homedir()`: `HOME`, also an empty one, or else the folder the system
/// has for the user.
#[allow(deprecated)]
pub fn homedir() -> String {
    let home = match std::env::var_os("HOME") {
        Some(home) => Some(home),
        None => std::env::home_dir().map(std::path::PathBuf::into_os_string),
    };
    match home {
        Some(home) => home.to_string_lossy().into_owned(),
        None => outside_v1("os.homedir() of a user without a home folder"),
    }
}

/// `process.stdout.write(s)`. A closed stdout is ignored.
pub fn stdout_write(s: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(s.as_bytes());
    let _ = out.flush();
}

/// `process.stderr.write(s)`. A closed stderr is ignored.
pub fn stderr_write(s: &str) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_all(s.as_bytes());
    let _ = err.flush();
}

/// `console.log(s)`: `s` and a newline on stdout.
pub fn console_log(s: &str) {
    stdout_write(&format!("{s}\n"));
}

/// `console.error(s)`: `s` and a newline on stderr.
pub fn console_error(s: &str) {
    stderr_write(&format!("{s}\n"));
}

/// `process.exitCode = code`.
pub fn set_exit_code(code: i32) {
    EXIT_CODE.store(code, AtomicOrdering::SeqCst);
}

/// The current `process.exitCode` (0 when never set).
pub fn exit_code() -> i32 {
    EXIT_CODE.load(AtomicOrdering::SeqCst)
}

/// `process.exit(code)`: flushes stdout and stderr, then ends the process.
pub fn exit(code: i32) -> ! {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::exit(code)
}

fn decode(bytes: Vec<u8>) -> String {
    // Node decodes "utf8" lossily and keeps a byte order mark.
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

/// `fs.readFileSync(path, "utf8")`; errors read like Node's (ENOENT,
/// EACCES, EISDIR).
pub fn read_file_utf8(path: &str) -> std::io::Result<String> {
    std::fs::read(path).map(decode).map_err(|e| {
        // A folder opens; reading it fails, and Node names no path.
        if e.kind() == std::io::ErrorKind::IsADirectory {
            std::io::Error::new(e.kind(), "EISDIR: illegal operation on a directory, read")
        } else {
            node_io_error(e, path, "open")
        }
    })
}

/// `fs.readFileSync(0, "utf8")`: all of standard input.
pub fn read_stdin_utf8() -> std::io::Result<String> {
    let mut bytes = Vec::new();
    std::io::stdin().lock().read_to_end(&mut bytes)?;
    Ok(decode(bytes))
}

/// `fs.writeFileSync(path, content)`, and with `{ mode }` (`Some(0o600)`):
/// the permission bits of a file it makes (the umask applies, as in Node;
/// a file that exists keeps its bits). `None` is Node's default 0o666.
/// Every function here that changes files has a name of its own starting
/// with `rt_`, which no project name takes: only functions whose
/// TypeScript code changes files may call them.
pub fn rt_write_file(path: &str, content: &str, mode: Option<u32>) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    check_mode(path, "open", mode.unwrap_or(0o666), false)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode.unwrap_or(0o666))
        .open(path)
        .and_then(|mut file| file.write_all(content.as_bytes()))
        .map_err(|e| node_io_error(e, path, "open"))
}

/// `fs.appendFileSync(path, content)`: adds to the end, making the file
/// when it is missing, with `mode` as in [`rt_write_file`].
pub fn rt_append_file(path: &str, content: &str, mode: Option<u32>) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    check_mode(path, "open", mode.unwrap_or(0o666), false)?;
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(mode.unwrap_or(0o666))
        .open(path)
        .and_then(|mut file| file.write_all(content.as_bytes()))
        .map_err(|e| node_io_error(e, path, "open"))
}

/// `fs.mkdirSync(path)` (`recursive` false) and `fs.mkdirSync(path, {
/// recursive: true })`, which also makes the missing parents and takes a
/// folder that exists. `mode` (`{ mode: 0o700 }` or `mkdirSync(path,
/// 0o700)`) is the permission bits of every folder it makes, parents too,
/// as in Node; the umask applies. `None` is Node's default 0o777. Errors
/// read like Node's (`EEXIST: file already exists, mkdir 'd'`). The folder
/// name Node returns with `recursive` is outside v1.
pub fn rt_mkdir(path: &str, recursive: bool, mode: Option<u32>) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let made = if path.is_empty() {
        Err(std::io::Error::from(std::io::ErrorKind::NotFound))
    } else if let Err(e) = check_mode(path, "mkdir", mode.unwrap_or(0o777), true) {
        return Err(e);
    } else {
        std::fs::DirBuilder::new()
            .recursive(recursive)
            .mode(mode.unwrap_or(0o777))
            .create(path)
    };
    made.map_err(|e| node_io_error(e, path, "mkdir"))
}

// Issue #71: the most permission bits the program may give a file and a
// folder it makes, from the TypeScript original's calls (`None`: no cap).
// `src/main.rs` seals them before any module runs; a later call changes
// nothing. Not public: the prompt shows the public items only.
struct ModeCaps {
    file: Option<u32>,
    folder: Option<u32>,
}

static MODE_CAPS: std::sync::OnceLock<ModeCaps> = std::sync::OnceLock::new();

pub(crate) fn seal_mode_caps(file: Option<u32>, folder: Option<u32>) {
    let _ = MODE_CAPS.set(ModeCaps { file, folder });
}

// Refuses `mode` past its kind's cap right before the system call, in
// Node's words: `EACCES: permission bits 0777 are more than the original
// program gives (0755), mkdir 'd'`.
fn check_mode(path: &str, op: &str, mode: u32, folder: bool) -> std::io::Result<()> {
    let caps = MODE_CAPS.get_or_init(|| ModeCaps {
        file: None,
        folder: None,
    });
    let cap = if folder { caps.folder } else { caps.file };
    match cap {
        Some(cap) if mode & 0o7777 & !cap != 0 => Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "EACCES: permission bits {:04o} are more than the original program gives ({cap:04o}), {op} '{path}'",
                mode & 0o7777
            ),
        )),
        _ => Ok(()),
    }
}

/// `fs.existsSync(path)`.
pub fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Todo {
        id: f64,
        title: String,
        #[serde(
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "json_given"
        )]
        due: Option<String>,
        #[serde(rename = "nextId")]
        next_id: Option<f64>,
    }

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    #[serde(tag = "kind")]
    enum Shape {
        #[serde(rename = "circle")]
        Circle { r: f64 },
        #[serde(rename = "dot")]
        Dot,
    }

    type ById = indexmap::IndexMap<String, f64>;

    /// The value `read` gives, printed, or the message it ends the program
    /// with.
    fn read_with<T: serde::Serialize>(read: fn(serde_json::Value) -> T, text: &str) -> String {
        let value = json_parse(text).unwrap();
        match std::panic::catch_unwind(|| json_stringify(&read(value), 0)) {
            Ok(printed) => printed,
            Err(message) => message.downcast_ref::<String>().unwrap().clone(),
        }
    }

    fn read_as<T: serde::de::DeserializeOwned + serde::Serialize>(text: &str) -> String {
        read_with(json_as::<T>, text)
    }

    /// Issue #189: a typed value is given only when it is written back as it
    /// was read.
    #[test]
    fn json_as_keeps_every_value_it_gives() {
        assert_eq!(
            json_as::<Vec<Todo>>(
                json_parse(r#"[{"id":1,"title":"a","due":"x","nextId":null}]"#).unwrap()
            ),
            [Todo {
                id: 1.0,
                title: "a".into(),
                due: Some("x".into()),
                next_id: None
            }]
        );
        for text in [
            r#"[]"#,
            r#"[{"id":1.5,"title":"","nextId":2}]"#,
            r#"[{"id":-1e-7,"title":"사과","due":"","nextId":null}]"#,
        ] {
            assert_eq!(read_as::<Vec<Todo>>(text), text);
        }
        // Numbers a double rounds, `-0` and white space print as in Node.
        assert_eq!(
            read_as::<Vec<f64>>("[ 9007199254740993, -0, 1E3, 9223372036854775807 ]"),
            "[9007199254740992,0,1000,9223372036854776000]"
        );
        for text in [r#"{"kind":"circle","r":2}"#, r#"{"kind":"dot"}"#] {
            assert_eq!(read_as::<Shape>(text), text);
        }
        // Integer keys come first in JavaScript, in the text or not.
        assert_eq!(
            read_as::<ById>(r#"{"b":4,"10":1,"2":3,"01":5}"#),
            r#"{"2":3,"10":1,"b":4,"01":5}"#
        );
        let any = r#"{"b":1,"a":[null,{"z":true}]}"#;
        assert_eq!(read_as::<serde_json::Value>(any), any);
    }

    #[test]
    fn json_as_stops_where_the_type_cannot_hold_what_was_read() {
        let differs = |at: &str| {
            format!(
                "a JSON value does not fit its declared type (outside rustport v1): {at} would not be written back as it was read"
            )
        };
        for (text, at) in [
            // A key the type does not declare: at the end, in the middle.
            (
                r#"[{"id":1,"title":"a","nextId":null,"note":"keep"}]"#,
                "$[0].note",
            ),
            (
                r#"[{"id":1,"note":"keep","title":"a","nextId":null}]"#,
                "$[0].note",
            ),
            // Another key order.
            (r#"[{"title":"a","id":1,"nextId":null}]"#, "$[0].title"),
            // A key the type prints although the text has none.
            (r#"[{"id":1,"title":"a"}]"#, "$[0].nextId"),
        ] {
            assert_eq!(read_as::<Vec<Todo>>(text), differs(at), "{text}");
        }
        assert_eq!(
            read_as::<Shape>(r#"{"r":2,"kind":"circle"}"#),
            differs("$.r")
        );
        assert_eq!(read_as::<Shape>(r#"{"kind":"dot","r":2}"#), differs("$.r"));
        // A missing field, a value of another type, an unknown variant.
        for (message, want) in [
            (
                read_as::<Vec<Todo>>(r#"[{"id":1}]"#),
                "missing field `title`",
            ),
            (
                read_as::<Vec<Todo>>(r#"[{"id":"1","title":"a"}]"#),
                "invalid type: string \"1\", expected f64",
            ),
            (
                read_as::<Vec<Todo>>(r#"[{"id":1,"title":"a","due":null,"nextId":null}]"#),
                "invalid type: null, expected a string",
            ),
            (
                read_as::<Vec<Todo>>(r#"{"todos":[]}"#),
                "invalid type: map, expected a sequence",
            ),
            (
                read_as::<Vec<f64>>("[1e400]"),
                "invalid type: null, expected f64",
            ),
            (
                read_as::<Shape>(r#"{"kind":"box"}"#),
                "unknown variant `box`, expected `circle` or `dot`",
            ),
        ] {
            assert_eq!(
                message,
                format!(
                    "a JSON value does not fit its declared type (outside rustport v1): {want}"
                )
            );
        }
    }

    /// A key or a value of the data in the message does not reach the
    /// terminal as it is, nor at any length.
    #[test]
    fn json_as_shows_keys_of_the_data_escaped_and_cut() {
        let message = |shown: &str| {
            format!("a JSON value does not fit its declared type (outside rustport v1): {shown}")
        };
        let differs =
            |at: &str| message(&format!("$.{at} would not be written back as it was read"));
        let with_key = |key: &str| {
            let text = format!(r#"{{"kind":"circle","r":2,"{key}":1}}"#);
            read_as::<Shape>(&text)
        };
        assert_eq!(
            with_key(r"\u001b[2J\n\u202ex\u2066\u2028"),
            differs(r"\u{1b}[2J\n\u{202e}x\u{2066}\u{2028}")
        );
        assert_eq!(with_key("키 é `x`"), differs("키 é `x`"));
        // The path is the key and the dot before it: 200 characters, 201.
        let long = "가".repeat(199);
        assert_eq!(with_key(&long), differs(&long));
        let longer = "가".repeat(200);
        let (start, end) = ("가".repeat(99), "가".repeat(100));
        assert_eq!(with_key(&longer), differs(&format!("{start} ... {end}")));
        assert_eq!(
            read_with(json_as_declared::<Shape>, r#"{"kind":"\u001b[2J\u202e"}"#),
            message(r"unknown variant `\u{1b}[2J\u{202e}`, expected `circle` or `dot`")
        );
        let kind = "k".repeat(300);
        assert_eq!(
            read_as::<Shape>(&format!(r#"{{"kind":"{kind}"}}"#)),
            message(&format!(
                "unknown variant `{} ... {}`, expected `circle` or `dot`",
                "k".repeat(83),
                "k".repeat(71)
            ))
        );
    }

    /// Issue #189: where only declared fields are read, other keys and the
    /// order of keys do not end the program; what the type cannot hold does.
    #[test]
    fn json_as_declared_leaves_out_only_keys_the_type_does_not_have() {
        let read = |text: &str| read_with(json_as_declared::<Vec<Todo>>, text);
        for (text, want) in [
            ("[]", "[]"),
            (
                r#"[{"nextId":2,"note":null,"due":"x","tags":[{"a":1}],"title":"a","id":1}]"#,
                r#"[{"id":1,"title":"a","due":"x","nextId":2}]"#,
            ),
            (
                r#"[{"id":1,"title":"a","nextId":null,"__proto__":1}]"#,
                r#"[{"id":1,"title":"a","nextId":null}]"#,
            ),
        ] {
            assert_eq!(read(text), want, "{text}");
        }
        let shape = |text: &str| read_with(json_as_declared::<Shape>, text);
        assert_eq!(
            shape(r#"{"r":2,"x":0,"kind":"circle"}"#),
            r#"{"kind":"circle","r":2}"#
        );
        // A record keeps every key.
        let by_id = r#"{"2":3,"10":1,"b":4}"#;
        assert_eq!(read_with(json_as_declared::<ById>, by_id), by_id);

        for (message, want) in [
            (read(r#"[{"id":1,"nextId":2}]"#), "missing field `title`"),
            (
                read(r#"[{"id":1,"title":"a"}]"#),
                "$[0].nextId is not as the type declares it",
            ),
            (
                read(r#"[{"id":1,"title":2,"nextId":2}]"#),
                "invalid type: integer `2`, expected a string",
            ),
            // `todo.due` is `null` in JavaScript, not `undefined`.
            (
                read(r#"[{"id":1,"title":"a","due":null,"nextId":2}]"#),
                "invalid type: null, expected a string",
            ),
            // serde would take the fields of a struct from a list.
            (
                read(r#"[[1,"a","x",2]]"#),
                "$[0] is not as the type declares it",
            ),
            (
                shape(r#"{"kind":"box"}"#),
                "unknown variant `box`, expected `circle` or `dot`",
            ),
        ] {
            assert_eq!(
                message,
                format!(
                    "a JSON value does not fit its declared type (outside rustport v1): {want}"
                )
            );
        }
    }

    /// An optional field of any type keeps a `null` the text has.
    #[test]
    fn json_given_tells_null_from_a_field_that_is_not_there() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Extra {
            #[serde(
                skip_serializing_if = "Option::is_none",
                default,
                deserialize_with = "json_given"
            )]
            extra: Option<serde_json::Value>,
        }
        for text in ["{}", r#"{"extra":null}"#, r#"{"extra":{"b":[]}}"#] {
            assert_eq!(read_as::<Extra>(text), text);
            assert_eq!(read_with(json_as_declared::<Extra>, text), text);
        }
    }

    #[test]
    fn argv_names_the_entry_file_after_node() {
        assert_eq!(argv()[..2], ["node", "main.ts"]);
        set_script("todo.ts");
        assert_eq!(argv()[..2], ["node", "todo.ts"]);
    }

    /// Number keys compare as `Map`'s SameValueZero and keep insertion
    /// order: `-0` is `+0`, `NaN` is one key, integers past 2^53 stay
    /// apart where the numbers do.
    #[test]
    fn number_keys_compare_as_map_does() {
        let mut m: indexmap::IndexMap<NumKey, &str> = indexmap::IndexMap::new();
        for (k, v) in [
            (3.0, "three"),
            (-0.0, "minus zero"),
            (f64::NAN, "nan"),
            (9007199254740994.0, "2^53+2"),
            (1e300, "big"),
            (-f64::INFINITY, "-inf"),
        ] {
            m.insert(NumKey::new(k), v);
        }
        m.insert(NumKey::new(0.0), "zero");
        m.insert(NumKey::new(-f64::NAN), "nan again");
        m.insert(NumKey::new(9007199254740992.0), "2^53");
        let keys: Vec<f64> = m.keys().map(|k| k.value()).collect();
        assert_eq!(keys.len(), 7);
        assert_eq!(keys[0], 3.0);
        assert_eq!(keys[1].to_bits(), 0.0f64.to_bits(), "+0, not -0");
        assert!(keys[2].is_nan());
        assert_eq!(keys[3], 9007199254740994.0);
        assert_eq!(keys[4], 1e300);
        assert_eq!(keys[5], f64::NEG_INFINITY);
        assert_eq!(keys[6], 9007199254740992.0);
        assert_eq!(m[&NumKey::new(0.0)], "zero");
        assert_eq!(m[&NumKey::from(f64::NAN)], "nan again");
        // 2^53 + 1 is the number 2^53 in JavaScript too.
        assert_eq!(m[&NumKey::new(9007199254740993.0)], "2^53");
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            "{\"3\":\"three\",\"0\":\"zero\",\"NaN\":\"nan again\",\"9007199254740994\":\"2^53+2\",\"1e+300\":\"big\",\"-Infinity\":\"-inf\",\"9007199254740992\":\"2^53\"}"
        );
    }

    #[test]
    fn errors_read_like_node() {
        let message = |text: &str| json_parse(text).unwrap_err().message;
        assert_eq!(message(""), "Unexpected end of JSON input");
        assert_eq!(message("nul"), "Unexpected end of JSON input");
        assert_eq!(
            message("hello"),
            "Unexpected token 'h', \"hello\" is not valid JSON"
        );
        assert_eq!(
            message("{\"a\":1}x"),
            "Unexpected non-whitespace character after JSON at position 7 (line 1 column 8)"
        );
        assert_eq!(
            message("{a:1}"),
            "Expected property name or '}' in JSON at position 1 (line 1 column 2)"
        );
        assert_eq!(json_parse("hello").unwrap_err().name, "SyntaxError");
        assert_eq!(
            read_file_utf8("/nonexistent-rustport/x.json")
                .unwrap_err()
                .to_string(),
            "ENOENT: no such file or directory, open '/nonexistent-rustport/x.json'"
        );
        assert_eq!(
            read_file_utf8("/").unwrap_err().to_string(),
            "EISDIR: illegal operation on a directory, read"
        );
        // Node 26: `writeFileSync(<folder>)` fails at `open`.
        let dir = std::env::temp_dir();
        let dir = dir.to_str().unwrap();
        assert_eq!(
            rt_write_file(dir, "x", None).unwrap_err().to_string(),
            format!("EISDIR: illegal operation on a directory, open '{dir}'")
        );
    }

    /// `appendFileSync` and `mkdirSync`: what Node 26.12.1 did and printed
    /// for the same calls (paths relative to a fresh folder holding a file
    /// `f` and a folder `d`; Node prints the path as given).
    #[test]
    fn file_changes_act_and_fail_like_node() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().to_str().unwrap();
        let at = |rel: &str| format!("{base}/{rel}");
        rt_write_file(&at("f"), "x", None).unwrap();
        rt_mkdir(&at("d"), false, None).unwrap();
        rt_append_file(&at("a.txt"), "one\n", None).unwrap();
        rt_append_file(&at("a.txt"), "two\n", None).unwrap();
        assert_eq!(read_file_utf8(&at("a.txt")).unwrap(), "one\ntwo\n");
        let failed = |e: std::io::Error| e.to_string().replace(&format!("{base}/"), "");
        for (rel, want) in [
            (
                "nope/a.txt",
                "ENOENT: no such file or directory, open 'nope/a.txt'",
            ),
            ("d", "EISDIR: illegal operation on a directory, open 'd'"),
            ("f/a.txt", "ENOTDIR: not a directory, open 'f/a.txt'"),
        ] {
            assert_eq!(
                failed(rt_append_file(&at(rel), "x", None).unwrap_err()),
                want,
                "{rel}"
            );
        }
        for (rel, recursive, want) in [
            ("m", false, None),
            ("d", false, Some("EEXIST: file already exists, mkdir 'd'")),
            ("f", false, Some("EEXIST: file already exists, mkdir 'f'")),
            (
                "p/q",
                false,
                Some("ENOENT: no such file or directory, mkdir 'p/q'"),
            ),
            ("f/q", false, Some("ENOTDIR: not a directory, mkdir 'f/q'")),
            ("r/s/t", true, None),
            ("d", true, None),
            ("f", true, Some("EEXIST: file already exists, mkdir 'f'")),
            (
                "f/q/r",
                true,
                Some("ENOTDIR: not a directory, mkdir 'f/q/r'"),
            ),
            ("f/q", true, Some("ENOTDIR: not a directory, mkdir 'f/q'")),
            ("u/v/", true, None),
        ] {
            let made = rt_mkdir(&at(rel), recursive, None);
            assert_eq!(
                made.map_err(failed).err().as_deref(),
                want,
                "{rel} {recursive}"
            );
        }
        assert!(std::path::Path::new(&at("r/s/t")).is_dir());
        assert!(std::path::Path::new(&at("u/v")).is_dir());
        for recursive in [false, true] {
            assert_eq!(
                rt_mkdir("", recursive, None).unwrap_err().to_string(),
                "ENOENT: no such file or directory, mkdir ''"
            );
        }
    }

    /// `{ mode }` as Node 26.12.1 applied it (umask 002 there; 0o600 and
    /// 0o700 have no bits a usual umask takes away): a file it makes gets
    /// the mode, a file that exists keeps its bits, and recursive
    /// `mkdirSync` gives every folder it makes the mode. Without a mode the
    /// bits are what a plain create gives under this process's umask.
    #[test]
    fn mode_bits_apply_like_node() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().to_str().unwrap();
        let at = |rel: &str| format!("{base}/{rel}");
        let bits = |rel: &str| std::fs::metadata(at(rel)).unwrap().permissions().mode() & 0o777;
        rt_write_file(&at("w600"), "x", Some(0o600)).unwrap();
        assert_eq!(bits("w600"), 0o600);
        rt_write_file(&at("w600"), "y", Some(0o644)).unwrap();
        assert_eq!(bits("w600"), 0o600);
        assert_eq!(read_file_utf8(&at("w600")).unwrap(), "y");
        rt_append_file(&at("a600"), "x", Some(0o600)).unwrap();
        assert_eq!(bits("a600"), 0o600);
        rt_mkdir(&at("d700"), false, Some(0o700)).unwrap();
        assert_eq!(bits("d700"), 0o700);
        rt_mkdir(&at("r/s/t"), true, Some(0o700)).unwrap();
        for rel in ["r", "r/s", "r/s/t"] {
            assert_eq!(bits(rel), 0o700, "{rel}");
        }
        // Defaults: 0o666 and 0o777 under the umask, as a plain create.
        std::fs::write(at("plain"), "x").unwrap();
        std::fs::create_dir(at("plain-d")).unwrap();
        rt_write_file(&at("wdef"), "x", None).unwrap();
        rt_append_file(&at("adef"), "x", None).unwrap();
        rt_mkdir(&at("ddef/e"), true, None).unwrap();
        assert_eq!(bits("wdef"), bits("plain"));
        assert_eq!(bits("adef"), bits("plain"));
        assert_eq!(bits("ddef"), bits("plain-d"));
        assert_eq!(bits("ddef/e"), bits("plain-d"));
    }

    #[test]
    fn numbers_print_like_javascript() {
        for (n, text) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (-42.0, "-42"),
            (1000000000000.0, "1000000000000"),
            (0.1, "0.1"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1.5, "1.5"),
            (123.456, "123.456"),
            (1e21, "1e+21"),
            (1.5e22, "1.5e+22"),
            (1e-7, "1e-7"),
            (0.000001, "0.000001"),
            (1.25e-7, "1.25e-7"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (123456789012345680000.0, "123456789012345680000"),
            // Issue #196: two shortest forms are equally near, and the last
            // digit is the even one, below or above the number.
            (992800745259014.0 + 0.25, "992800745259014.2"),
            (-992800745259014.0 - 0.25, "-992800745259014.2"),
            (992800745259014.0 + 0.75, "992800745259014.8"),
            (100000000000000.0 + 0.125, "100000000000000.12"),
            (100000000000000.0 + 0.375, "100000000000000.38"),
            (2_f64.powi(-25), "2.9802322387695312e-8"),
            // The even form of 2^-24 reads back as another number.
            (2_f64.powi(-24), "5.960464477539063e-8"),
            // Not halfway: one digit more is needed or the forms differ.
            (992800745259014.4, "992800745259014.4"),
            (2_f64.powi(-23), "1.1920928955078125e-7"),
            (2_f64.powi(-44), "5.684341886080802e-14"),
            (5e-324, "5e-324"),
        ] {
            assert_eq!(number_to_string(n), text, "{n:?}");
        }
        assert_eq!(to_fixed(1.005, 2), "1.00");
        assert_eq!(to_fixed(0.125, 2), "0.13");
        assert_eq!(to_fixed(-0.0001, 2), "-0.00");
        assert_eq!(to_fixed(-0.004, 2), "-0.00");
        assert_eq!(to_fixed(-0.0, 2), "0.00");
        assert_eq!(to_fixed(-1.005, 2), "-1.00");
        assert_eq!(to_fixed(2.5, 0), "3");
    }

    #[test]
    fn numbers_parse_like_javascript() {
        assert_eq!(parse_number(" 12 "), 12.0);
        assert_eq!(parse_number(""), 0.0);
        assert_eq!(parse_number("1e3"), 1000.0);
        assert_eq!(parse_number("0x10"), 16.0);
        assert_eq!(parse_number("-Infinity"), f64::NEG_INFINITY);
        assert!(parse_number("12abc").is_nan());
        assert!(parse_number("inf").is_nan());
        assert!(parse_number("1_000").is_nan());
        assert_eq!(parse_number(".5"), 0.5);
        assert_eq!(parse_int("42px", None), 42.0);
        assert_eq!(parse_int("0x1f", None), 31.0);
        assert!(parse_int("px", None).is_nan());
        assert_eq!(parse_float("2.5abc"), 2.5);
        assert_eq!(math_round(2.5), 3.0);
        assert_eq!(math_round(-2.5), -2.0);
        assert_eq!(to_int32(4294967297.0), 1);
    }

    #[test]
    fn strings_count_utf16_units_and_trim_javascript_space() {
        assert_eq!(len("가나"), 2);
        assert_eq!(len("a😀"), 3);
        assert_eq!(pad_start("7", 3, " "), "  7");
        assert_eq!(pad_end("가", 3, "."), "가..");
        assert_eq!(pad_start("abc", 2, " "), "abc");
        assert_eq!(trim("\u{feff} x \u{a0}"), "x");
        assert_eq!(trim("\u{85}x"), "\u{85}x");
        assert_eq!(compare_strings("a", "b"), Ordering::Less);
        assert_eq!(compare_strings("\u{ff61}", "😀"), Ordering::Greater);
        assert_eq!(slice("hello", 1.0, Some(-1.0)), "ell");
        assert_eq!(slice("hello", -3.0, None), "llo");
        assert_eq!(json_quote("a\"b\n가"), "\"a\\\"b\\n가\"");
    }

    #[derive(serde::Serialize)]
    struct Row {
        name: String,
        #[serde(rename = "lastDate")]
        last_date: String,
        amount: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        period: Option<Vec<f64>>,
        empty: Vec<f64>,
    }

    #[test]
    fn json_prints_like_javascript() {
        let row = Row {
            name: "b".into(),
            last_date: "2026".into(),
            amount: -1500.0,
            note: None,
            period: None,
            empty: vec![],
        };
        assert_eq!(
            json_stringify(&row, 2),
            "{\n  \"name\": \"b\",\n  \"lastDate\": \"2026\",\n  \"amount\": -1500,\n  \"period\": null,\n  \"empty\": []\n}"
        );
        assert_eq!(json_stringify(&vec![1.5, 2.0], 0), "[1.5,2]");
        assert_eq!(json_stringify(&f64::NAN, 0), "null");
    }
}
