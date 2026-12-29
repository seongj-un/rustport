//! `String.format` and `printf`: `java.util.Formatter` with the root locale.
//!
//! - Conversions: `%b %h %s %c %d %o %x %e %f %g %% %n`, the upper-case forms
//!   Java has, the flags `- # + space 0 , (`, width, precision, `%2$s` and
//!   `%<s`.
//! - `%f`, `%e` and `%g` round the digits `Double.toString` writes, a half
//!   up: `%.2f` of 1.005 is `1.01`, though the number is a little smaller. A
//!   `float` is made a `double` first.
//! - Dates (`%tY`) and `%a` stop the program with a message.

use super::decimal::{self, Decimal};
use super::{JString, Object, Text, Throwable, V, character};

/// `String.format(format, args...)`: `jvm::format::format("%d %s",
/// &[jvm::v(&n), jvm::v(&name)])`, or `jvm::format!("%d %s", n, name)`.
pub fn format(format: impl Into<JString>, args: &[V]) -> Result<JString, Throwable> {
    let mut units = Vec::new();
    format_to(&mut |s| units.extend(s.to_units()), format, args)?;
    Ok(JString::from_units(&units))
}

/// `out.printf(format, args...)`, piece by piece, as Java writes it: what
/// comes before a conversion that throws is written.
pub fn format_to(
    out: &mut dyn FnMut(&JString),
    format: impl Into<JString>,
    args: &[V],
) -> Result<(), Throwable> {
    let out = &mut |before, text: &JString, after| {
        if before + after == 0 {
            return out(text);
        }
        let [before, after] = [before, after].map(|n| JString::new(&" ".repeat(n)));
        out(&before.concat(text).concat(after));
    };
    format_apart(out, &format.into(), args)
}

/// The same, where `out` gets each piece with the number of spaces before
/// and after it that fill the width.
pub(super) fn format_apart(
    out: &mut dyn FnMut(usize, &JString, usize),
    format: &JString,
    args: &[V],
) -> Result<(), Throwable> {
    // The argument of the last conversion, for `%<s`, and how many `%s`
    // without an index there were.
    let (mut last, mut ordinary) = (None, 0);
    for piece in parse(format)? {
        let spec = match piece {
            Piece::Text(text) => {
                out(0, &text, 0);
                continue;
            }
            Piece::Spec(spec) => spec,
        };
        if spec.conversion == 'n' {
            out(0, &"\n".into(), 0);
            continue;
        }
        if spec.conversion == '%' {
            spec.pad(out, &"%".into());
            continue;
        }
        let index = match spec.index {
            Index::Last => last,
            Index::Next => {
                ordinary += 1;
                Some(ordinary - 1)
            }
            Index::At(n) => Some(n - 1),
        };
        last = index;
        let Some(arg) = index.and_then(|i| args.get(i)) else {
            return Err(thrown(
                "MissingFormatArgument",
                "Format specifier '".to_string() + &spec.text() + "'",
            ));
        };
        spec.pad(out, &spec.print(arg)?);
    }
    Ok(())
}

fn thrown(kind: &str, message: impl Text) -> Throwable {
    Throwable::new(&format!("java.util.{kind}Exception"), message)
}

enum Piece {
    Text(JString),
    Spec(Spec),
}

#[derive(Clone, Copy)]
enum Index {
    /// `%s`.
    Next,
    /// `%<s`.
    Last,
    /// `%2$s`, from 1.
    At(usize),
}

/// The flags in the order Java writes them in messages. `^` stands for an
/// upper-case conversion there.
const FLAGS: &str = "-^#+ 0,(<";

struct Spec {
    index: Index,
    flags: String,
    width: Option<i32>,
    precision: Option<i32>,
    /// In lower case.
    conversion: char,
    upper: bool,
}

fn parse(format: &JString) -> Result<Vec<Piece>, Throwable> {
    let units = format.to_units();
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < units.len() {
        let end = units[at..]
            .iter()
            .position(|u| *u == u16::from(b'%'))
            .map_or(units.len(), |n| at + n);
        if end > at {
            pieces.push(Piece::Text(JString::from_units(&units[at..end])));
        }
        if end == units.len() {
            break;
        }
        let (spec, next) = parse_spec(&units, end + 1)?;
        pieces.push(Piece::Spec(spec));
        at = next;
    }
    Ok(pieces)
}

/// Reads one conversion after its `%`; also gives where it ends.
fn parse_spec(units: &[u16], start: usize) -> Result<(Spec, usize), Throwable> {
    let char_at = |i: usize| match units.get(i) {
        Some(u) => char::from_u32(u32::from(*u)).unwrap_or('\u{FFFD}'),
        None => '\0',
    };
    // Text that is no conversion is reported by its first character.
    let unknown = |i: usize| {
        let unit = units.get(i).copied().unwrap_or(b'%'.into());
        thrown(
            "UnknownFormatConversion",
            JString::new("Conversion = '")
                .concat(JString::from_units(&[unit]))
                .concat("'"),
        )
    };
    let digits = |from: usize| {
        let count = (from..)
            .take_while(|i| char_at(*i).is_ascii_digit())
            .count();
        let text: String = (from..from + count).map(char_at).collect();
        (text, from + count)
    };
    let mut at = start;
    let mut index = Index::Next;
    let mut bad_index = None;
    let (number, after) = digits(at);
    if !number.is_empty() && char_at(after) == '$' {
        match number.parse::<i32>() {
            Ok(0) => bad_index = Some("Illegal format argument index = 0"),
            Ok(n) => index = Index::At(n as usize),
            Err(_) => bad_index = Some("Format argument index: (not representable as int)"),
        }
        at = after + 1;
    }
    let mut flags = String::new();
    let mut twice = None;
    while FLAGS.contains(char_at(at)) && char_at(at) != '^' {
        let c = char_at(at);
        twice = twice.or(flags.contains(c).then_some(c));
        flags.push(c);
        at += 1;
    }
    let (width, after) = digits(at);
    at = after;
    let mut precision = String::new();
    if char_at(at) == '.' {
        (precision, at) = digits(at + 1);
        if precision.is_empty() {
            return Err(unknown(start));
        }
    }
    let c = char_at(at);
    if !(c.is_ascii_alphabetic() || c == '%') {
        return Err(unknown(start));
    }
    if let Some(message) = bad_index {
        return Err(thrown("IllegalFormatArgumentIndex", message));
    }
    if let Some(c) = twice {
        return Err(thrown("DuplicateFormatFlags", format!("Flags = '{c}'")));
    }
    if flags.contains('<') {
        index = Index::Last;
    }
    let number = |text: &str, kind: &str| match text {
        "" => Ok(None),
        text => match text.parse::<i32>() {
            Ok(n) => Ok(Some(n)),
            Err(_) => Err(thrown(kind, i32::MIN.to_string())),
        },
    };
    let width = number(&width, "IllegalFormatWidth")?;
    let precision = number(&precision, "IllegalFormatPrecision")?;
    if matches!(c, 't' | 'T' | 'a' | 'A') {
        super::unsupported(&format!("the conversion %{c} of String.format"));
    }
    if !"bBhHsScCdoxXeEfgGn%".contains(c) {
        return Err(unknown(at));
    }
    if c.is_ascii_uppercase() {
        flags.push('^');
    }
    let spec = Spec {
        index,
        flags: FLAGS.chars().filter(|c| flags.contains(*c)).collect(),
        width,
        precision,
        conversion: c.to_ascii_lowercase(),
        upper: c.is_ascii_uppercase(),
    };
    spec.check()?;
    Ok((spec, at + 1))
}

impl Spec {
    fn has(&self, flag: char) -> bool {
        self.flags.contains(flag)
    }

    /// The conversion as messages write it.
    fn text(&self) -> String {
        let mut text = String::from("%") + &self.flags.replace('^', "");
        match self.index {
            // `%%` takes no argument, so the JDK forgets which one it was.
            Index::At(n) if self.conversion != '%' => text += &format!("{n}$"),
            _ => {}
        }
        if let Some(width) = self.width {
            text += &width.to_string();
        }
        if let Some(precision) = self.precision {
            text += &format!(".{precision}");
        }
        text.push(if self.upper {
            self.conversion.to_ascii_uppercase()
        } else {
            self.conversion
        });
        text
    }

    /// Throws for the flags of `bad` that are there.
    fn refuse(&self, bad: &str) -> Result<(), Throwable> {
        let found: String = self.flags.chars().filter(|c| bad.contains(*c)).collect();
        if found.is_empty() {
            return Ok(());
        }
        Err(thrown(
            "FormatFlagsConversionMismatch",
            format!("Conversion = {}, Flags = {found}", self.conversion),
        ))
    }

    fn illegal_flags(&self) -> Throwable {
        thrown("IllegalFormatFlags", format!("Flags = '{}'", self.flags))
    }

    fn needs_width(&self, flags: &str) -> Result<(), Throwable> {
        if self.width.is_none() && self.flags.chars().any(|c| flags.contains(c)) {
            return Err(thrown("MissingFormatWidth", self.text()));
        }
        Ok(())
    }

    fn no_precision(&self) -> Result<(), Throwable> {
        match self.precision {
            Some(n) => Err(thrown("IllegalFormatPrecision", n.to_string())),
            None => Ok(()),
        }
    }

    /// What Java refuses before it looks at any argument.
    fn check(&self) -> Result<(), Throwable> {
        match self.conversion {
            'n' => {
                self.no_precision()?;
                if let Some(width) = self.width {
                    return Err(thrown("IllegalFormatWidth", width.to_string()));
                }
                if !self.flags.is_empty() {
                    return Err(self.illegal_flags());
                }
            }
            '%' => {
                self.no_precision()?;
                if !matches!(self.flags.as_str(), "" | "-") {
                    return Err(self.illegal_flags());
                }
                self.needs_width("-")?;
            }
            'b' | 'h' | 's' => {
                if self.conversion != 's' {
                    self.refuse("#")?;
                }
                self.needs_width("-")?;
                self.refuse("+ 0,(")?;
            }
            'c' => {
                self.no_precision()?;
                self.refuse("#+ 0,(")?;
                self.needs_width("-")?;
            }
            _ => {
                self.needs_width("-0")?;
                if self.has('+') && self.has(' ') || self.has('-') && self.has('0') {
                    return Err(self.illegal_flags());
                }
                match self.conversion {
                    'd' => {
                        self.no_precision()?;
                        self.refuse("#")?;
                    }
                    'o' | 'x' => {
                        self.no_precision()?;
                        self.refuse(",")?;
                    }
                    'e' => self.refuse(",")?,
                    'g' => self.refuse("#")?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Gives `text` to `out` in the width.
    fn pad(&self, out: &mut dyn FnMut(usize, &JString, usize), text: &JString) {
        let missing = (self.width.unwrap_or(0) - text.length()).max(0) as usize;
        match self.has('-') {
            true => out(0, text, missing),
            false => out(missing, text, 0),
        }
    }

    /// `text` cut to the precision, in upper case for `%S` and the like.
    fn cut(&self, text: JString) -> JString {
        let units = text.to_units();
        let text = match self.precision {
            Some(n) if (n as usize) < units.len() => JString::from_units(&units[..n as usize]),
            _ => text,
        };
        self.cased(text)
    }

    fn cased(&self, text: JString) -> JString {
        match self.upper {
            true => text.to_upper_case(),
            false => text,
        }
    }

    /// The text of `arg`, which is not yet in the width.
    fn print(&self, arg: &V) -> Result<JString, Throwable> {
        let mismatch = || {
            thrown(
                "IllegalFormatConversion",
                format!("{} != {}", self.conversion, arg.class_name()),
            )
        };
        if self.conversion == 's' {
            self.refuse("#")?;
        }
        Ok(match (self.conversion, arg) {
            ('b', V::Null) => self.cut("false".into()),
            ('b', V::Bool(b)) => self.cut(b.to_string().into()),
            ('b', _) => self.cut("true".into()),
            (_, V::Null) => self.cut("null".into()),
            ('s', arg) => self.cut(arg.to_jstring()),
            ('h', arg) => self.cut(super::integer::to_hex_string(arg.shown_hash_code())),
            ('c', V::Char(c)) => self.cased(JString::from_units(&[*c])),
            ('c', V::Byte(_) | V::Short(_) | V::Int(_)) => {
                let code = match *arg {
                    V::Byte(i) => i.into(),
                    V::Short(i) => i.into(),
                    V::Int(i) => i,
                    _ => 0,
                };
                let Ok(text) = character::to_string(code) else {
                    return Err(thrown(
                        "IllegalFormatCodePoint",
                        format!("Code point = 0x{code:x}"),
                    ));
                };
                self.cased(text)
            }
            ('d', V::Byte(i)) => self.decimal((*i).into()),
            ('d', V::Short(i)) => self.decimal((*i).into()),
            ('d', V::Int(i)) => self.decimal((*i).into()),
            ('d', V::Long(i)) => self.decimal(*i),
            ('o' | 'x', V::Byte(i)) => self.bits((*i as u8).into())?,
            ('o' | 'x', V::Short(i)) => self.bits((*i as u16).into())?,
            ('o' | 'x', V::Int(i)) => self.bits((*i as u32).into())?,
            ('o' | 'x', V::Long(i)) => self.bits(*i as u64)?,
            ('e' | 'f' | 'g', V::Float(x)) => self.real((*x).into()),
            ('e' | 'f' | 'g', V::Double(x)) => self.real(*x),
            _ => return Err(mismatch()),
        })
    }

    fn decimal(&self, value: i64) -> JString {
        self.signed(value < 0, &value.unsigned_abs().to_string())
    }

    /// `%o` and `%x`: the bits of the argument's own type.
    fn bits(&self, bits: u64) -> Result<JString, Throwable> {
        self.refuse("+ (")?;
        let (prefix, digits) = if self.conversion == 'x' {
            ("0x", format!("{bits:x}"))
        } else {
            ("0", format!("{bits:o}"))
        };
        let prefix = if self.has('#') { prefix } else { "" };
        Ok(self.cased(format!("{prefix}{}", self.zeros(&digits, prefix.len())).into()))
    }

    /// `digits` with zeros before them for the flag `0`, when `used`
    /// characters of the width are taken.
    fn zeros(&self, digits: &str, used: usize) -> String {
        let width = if self.has('0') {
            (self.width.unwrap_or(0) as usize).saturating_sub(used)
        } else {
            0
        };
        "0".repeat(width.saturating_sub(digits.len())) + digits
    }

    /// A number with its sign, the thousands apart for `,` and the zeros.
    fn signed(&self, negative: bool, digits: &str) -> JString {
        let (before, after) = match negative {
            true if self.has('(') => ("(", ")"),
            true => ("-", ""),
            false if self.has('+') => ("+", ""),
            false if self.has(' ') => (" ", ""),
            false => ("", ""),
        };
        let digits = if self.has(',') {
            grouped(digits)
        } else {
            digits.to_string()
        };
        let digits = self.zeros(&digits, before.len() + after.len());
        self.cased(format!("{before}{digits}{after}").into())
    }

    fn real(&self, x: f64) -> JString {
        if x.is_nan() {
            return self.cased("NaN".into());
        }
        let negative = x.is_sign_negative();
        if x.is_infinite() {
            // Without the zeros.
            let plain = Spec {
                flags: self.flags.replace(['0', ','], ""),
                ..*self
            };
            return plain.signed(negative, "Infinity");
        }
        let value = if x == 0.0 {
            Decimal {
                digits: String::new(),
                exponent: 0,
            }
        } else {
            decimal::shortest(x.abs())
        };
        let precision = self.precision.unwrap_or(6);
        let text = match self.conversion {
            'f' => fixed(&value, precision),
            'e' => scientific(&value, precision),
            _ => {
                // The size of the rounded number decides between the two.
                let precision = precision.max(1);
                let rounded = round(&value, precision);
                if x == 0.0 {
                    fixed(&value, precision - 1)
                } else if (-4..precision).contains(&rounded.exponent) {
                    fixed(&value, precision - 1 - rounded.exponent)
                } else {
                    scientific(&value, precision - 1)
                }
            }
        };
        let text = if self.has('#') && !text.contains('.') {
            match text.split_once('e') {
                Some((mantissa, exponent)) => format!("{mantissa}.e{exponent}"),
                None => text + ".",
            }
        } else {
            text
        };
        self.signed(negative, &text)
    }
}

/// `value` with at most `count` digits, a half up.
fn round(value: &Decimal, count: i32) -> Decimal {
    let Decimal { digits, exponent } = value;
    if count < 0 || digits.len() <= count as usize {
        return if count < 0 {
            Decimal {
                digits: String::new(),
                exponent: *exponent,
            }
        } else {
            value.clone()
        };
    }
    let (kept, rest) = digits.split_at(count as usize);
    if rest.as_bytes()[0] < b'5' {
        return Decimal {
            digits: kept.to_string(),
            exponent: *exponent,
        };
    }
    // One more in the last digit, carried over the nines.
    let kept = kept.trim_end_matches('9');
    match kept.as_bytes().last() {
        Some(last) => Decimal {
            digits: format!("{}{}", &kept[..kept.len() - 1], char::from(last + 1)),
            exponent: *exponent,
        },
        None => Decimal {
            digits: "1".into(),
            exponent: exponent + 1,
        },
    }
}

/// `digits` with zeros after them, `all` in all. (`format!` has no width
/// past 65,535.)
fn padded(digits: String, all: usize) -> String {
    let zeros = "0".repeat(all.saturating_sub(digits.len()));
    digits + &zeros
}

/// `d.ddd` with `places` digits after the point.
fn fixed(value: &Decimal, places: i32) -> String {
    let value = round(
        value,
        value.exponent.saturating_add(1).saturating_add(places),
    );
    // The digits from the first before the point to the last place.
    let lead = (-value.exponent).max(0) as usize;
    let whole = value.exponent.max(0) as usize + 1;
    let all = whole + places as usize;
    let digits = padded("0".repeat(lead.min(all)) + &value.digits, all);
    if places == 0 {
        digits
    } else {
        format!("{}.{}", &digits[..whole], &digits[whole..])
    }
}

/// `d.ddde+05` with `places` digits after the point.
fn scientific(value: &Decimal, places: i32) -> String {
    let value = round(value, places.saturating_add(1));
    let all = places as usize + 1;
    let digits = padded(value.digits, all);
    let point = if places == 0 { "" } else { "." };
    let sign = if value.exponent < 0 { '-' } else { '+' };
    format!(
        "{}{point}{}e{sign}{:02}",
        &digits[..1],
        &digits[1..],
        value.exponent.abs()
    )
}

/// `1234567.8` as `1,234,567.8`.
fn grouped(number: &str) -> String {
    let whole = number
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(number.len());
    let mut text = String::new();
    for (i, c) in number[..whole].char_indices() {
        if i > 0 && (whole - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(c);
    }
    text + &number[whole..]
}
