//! `json`: `dumps`/`dump` print like CPython's encoder (`ensure_ascii`
//! on by default, `indent`, `separators`, `sort_keys`, floats as
//! `repr`, `NaN`/`Infinity`), `loads`/`load` read like its decoder,
//! with the same `JSONDecodeError` messages (`Expecting value: line 1
//! column 1 (char 0)`).

use indexmap::IndexMap;

use super::{PyErr, TextIO, Value, float_repr};

/// The keyword arguments of `json.dumps`.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub indent: Option<usize>,
    pub ensure_ascii: bool,
    pub sort_keys: bool,
    /// `(item separator, key separator)`; Python's default is `(", ",
    /// ": ")`, or `(",", ": ")` with an indent.
    pub separators: Option<(String, String)>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            indent: None,
            ensure_ascii: true,
            sort_keys: false,
            separators: None,
        }
    }
}

impl Options {
    /// `indent=n`.
    pub fn indent(n: usize) -> Options {
        Options {
            indent: Some(n),
            ..Options::default()
        }
    }
}

/// `json.dumps(value, ...)` for a [`Value`].
pub fn dumps(value: &Value, options: &Options) -> String {
    let (item_sep, key_sep) = match &options.separators {
        Some((i, k)) => (i.clone(), k.clone()),
        None if options.indent.is_some() => (",".to_string(), ": ".to_string()),
        None => (", ".to_string(), ": ".to_string()),
    };
    let mut out = String::new();
    write_value(value, options, &item_sep, &key_sep, 0, &mut out);
    out
}

/// `json.dumps(x, ...)` for anything serde can serialize: structs become
/// objects with their fields in order, `Option::None` is `null`.
pub fn dumps_value<T: serde::Serialize + ?Sized>(x: &T, options: &Options) -> String {
    let value = serde_json::to_value(x)
        .map(|v| from_serde(&v))
        .unwrap_or(Value::None);
    dumps(&value, options)
}

/// `json.dump(value, f, ...)`.
pub fn dump(value: &Value, f: &TextIO, options: &Options) -> Result<(), PyErr> {
    f.write(&dumps(value, options)).map(|_| ())
}

fn from_serde(v: &serde_json::Value) -> Value {
    match v {
        serde_json::Value::Null => Value::None,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) if !n.is_f64() => Value::Int(i),
            _ => Value::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        serde_json::Value::String(s) => Value::Str(s.clone()),
        serde_json::Value::Array(items) => Value::List(items.iter().map(from_serde).collect()),
        serde_json::Value::Object(map) => Value::Dict(
            map.iter()
                .map(|(k, v)| (k.clone(), from_serde(v)))
                .collect(),
        ),
    }
}

fn newline(options: &Options, depth: usize, out: &mut String) {
    if let Some(n) = options.indent {
        out.push('\n');
        out.push_str(&" ".repeat(n * depth));
    }
}

fn write_value(
    value: &Value,
    options: &Options,
    item_sep: &str,
    key_sep: &str,
    depth: usize,
    out: &mut String,
) {
    match value {
        Value::None => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(x) => out.push_str(&float_text(*x)),
        Value::Str(s) => out.push_str(&quote(s, options.ensure_ascii)),
        Value::List(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                newline(options, depth + 1, out);
                write_value(item, options, item_sep, key_sep, depth + 1, out);
            }
            newline(options, depth, out);
            out.push(']');
        }
        Value::Dict(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            if options.sort_keys {
                entries.sort_by(|a, b| a.0.cmp(b.0));
            }
            out.push('{');
            for (i, (k, v)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                newline(options, depth + 1, out);
                out.push_str(&quote(k, options.ensure_ascii));
                out.push_str(key_sep);
                write_value(v, options, item_sep, key_sep, depth + 1, out);
            }
            newline(options, depth, out);
            out.push('}');
        }
    }
}

/// A float as `json.dumps` prints it.
fn float_text(x: f64) -> String {
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if x > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else {
        float_repr(x)
    }
}

/// A JSON string: with `ensure_ascii` every character outside space to
/// `~` is a `\uXXXX` escape (surrogate pairs above the BMP).
pub fn quote(s: &str, ensure_ascii: bool) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ensure_ascii && !(' '..='~').contains(&c) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `json.loads(text)`.
pub fn loads(text: &str) -> Result<Value, PyErr> {
    let chars: Vec<char> = text.chars().collect();
    if chars.first() == Some(&'\u{feff}') {
        return Err(decode_error(
            "Unexpected UTF-8 BOM (decode using utf-8-sig)",
            &chars,
            0,
        ));
    }
    let mut p = Parser { s: &chars };
    let at = p.skip(0);
    let (value, end) = p.value(at)?;
    let end = p.skip(end);
    if end != chars.len() {
        return Err(decode_error("Extra data", &chars, end));
    }
    Ok(value)
}

/// `json.load(f)`.
pub fn load(f: &TextIO) -> Result<Value, PyErr> {
    loads(&f.read()?)
}

/// `JSONDecodeError`: the message with the line, column and character
/// position (counted in characters, as Python counts).
fn decode_error(message: &str, s: &[char], pos: usize) -> PyErr {
    let line = s[..pos].iter().filter(|c| **c == '\n').count() + 1;
    let col = match s[..pos].iter().rposition(|c| *c == '\n') {
        Some(nl) => pos - nl,
        None => pos + 1,
    };
    PyErr::new(
        "json.JSONDecodeError",
        format!("{message}: line {line} column {col} (char {pos})"),
    )
}

struct Parser<'a> {
    s: &'a [char],
}

impl Parser<'_> {
    fn skip(&self, mut at: usize) -> usize {
        while at < self.s.len() && matches!(self.s[at], ' ' | '\t' | '\n' | '\r') {
            at += 1;
        }
        at
    }

    fn err(&self, message: &str, at: usize) -> PyErr {
        decode_error(message, self.s, at)
    }

    fn starts(&self, at: usize, word: &str) -> bool {
        let w: Vec<char> = word.chars().collect();
        self.s.len() >= at + w.len() && self.s[at..at + w.len()] == w[..]
    }

    fn value(&mut self, at: usize) -> Result<(Value, usize), PyErr> {
        let Some(&c) = self.s.get(at) else {
            return Err(self.err("Expecting value", at));
        };
        match c {
            '"' => {
                let (s, end) = self.string(at + 1)?;
                Ok((Value::Str(s), end))
            }
            '{' => self.object(at + 1),
            '[' => self.array(at + 1),
            'n' if self.starts(at, "null") => Ok((Value::None, at + 4)),
            't' if self.starts(at, "true") => Ok((Value::Bool(true), at + 4)),
            'f' if self.starts(at, "false") => Ok((Value::Bool(false), at + 5)),
            'N' if self.starts(at, "NaN") => Ok((Value::Float(f64::NAN), at + 3)),
            'I' if self.starts(at, "Infinity") => Ok((Value::Float(f64::INFINITY), at + 8)),
            '-' if self.starts(at, "-Infinity") => Ok((Value::Float(f64::NEG_INFINITY), at + 9)),
            '-' | '0'..='9' => self.number(at),
            _ => Err(self.err("Expecting value", at)),
        }
    }

    fn number(&self, at: usize) -> Result<(Value, usize), PyErr> {
        let s = self.s;
        let mut i = at;
        if s.get(i) == Some(&'-') {
            i += 1;
        }
        let int_start = i;
        match s.get(i) {
            Some('0') => i += 1,
            Some('1'..='9') => {
                while i < s.len() && s[i].is_ascii_digit() {
                    i += 1;
                }
            }
            _ => return Err(self.err("Expecting value", at)),
        }
        let _ = int_start;
        let mut float = false;
        if s.get(i) == Some(&'.') && s.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
            float = true;
            i += 1;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
        }
        if matches!(s.get(i), Some('e' | 'E')) {
            let mut j = i + 1;
            if matches!(s.get(j), Some('+' | '-')) {
                j += 1;
            }
            if s.get(j).is_some_and(|c| c.is_ascii_digit()) {
                float = true;
                while j < s.len() && s[j].is_ascii_digit() {
                    j += 1;
                }
                i = j;
            }
        }
        let text: String = s[at..i].iter().collect();
        let value = if float {
            Value::Float(text.parse().unwrap_or(f64::NAN))
        } else {
            match text.parse::<i64>() {
                Ok(n) => Value::Int(n),
                // Python's int has no limit; beyond 64 bits is out of v1.
                Err(_) => Value::Float(text.parse().unwrap_or(f64::NAN)),
            }
        };
        Ok((value, i))
    }

    /// A string whose opening quote is just before `at`.
    fn string(&self, at: usize) -> Result<(String, usize), PyErr> {
        let s = self.s;
        let begin = at - 1;
        let mut out = String::new();
        let mut i = at;
        loop {
            let Some(&c) = s.get(i) else {
                return Err(self.err("Unterminated string starting at", begin));
            };
            match c {
                '"' => return Ok((out, i + 1)),
                '\\' => {
                    let Some(&e) = s.get(i + 1) else {
                        return Err(self.err("Unterminated string starting at", begin));
                    };
                    match e {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let unit = self
                                .hex4(i + 2)
                                .ok_or_else(|| self.err("Invalid \\uXXXX escape", i + 1))?;
                            let mut next = i + 6;
                            let mut code = unit;
                            if (0xD800..0xDC00).contains(&unit)
                                && s.get(next) == Some(&'\\')
                                && s.get(next + 1) == Some(&'u')
                            {
                                if let Some(low) = self.hex4(next + 2) {
                                    if (0xDC00..0xE000).contains(&low) {
                                        code = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                                        next += 6;
                                    }
                                }
                            }
                            // A lone surrogate cannot be a Rust char.
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            i = next;
                            continue;
                        }
                        _ => return Err(self.err("Invalid \\escape", i)),
                    }
                    i += 2;
                }
                c if (c as u32) < 0x20 => {
                    return Err(self.err("Invalid control character at", i));
                }
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
    }

    fn hex4(&self, at: usize) -> Option<u32> {
        let digits: String = self.s.get(at..at + 4)?.iter().collect();
        if digits.chars().all(|c| c.is_ascii_hexdigit()) {
            u32::from_str_radix(&digits, 16).ok()
        } else {
            None
        }
    }

    fn object(&mut self, at: usize) -> Result<(Value, usize), PyErr> {
        let mut map = IndexMap::new();
        let mut i = self.skip(at);
        if self.s.get(i) == Some(&'}') {
            return Ok((Value::Dict(map), i + 1));
        }
        loop {
            if self.s.get(i) != Some(&'"') {
                return Err(self.err("Expecting property name enclosed in double quotes", i));
            }
            let (key, end) = self.string(i + 1)?;
            i = self.skip(end);
            if self.s.get(i) != Some(&':') {
                return Err(self.err("Expecting ':' delimiter", i));
            }
            i = self.skip(i + 1);
            let (value, end) = self.value(i)?;
            map.insert(key, value);
            i = self.skip(end);
            match self.s.get(i) {
                Some('}') => return Ok((Value::Dict(map), i + 1)),
                Some(',') => {
                    let comma = i;
                    i = self.skip(i + 1);
                    if self.s.get(i) == Some(&'}') {
                        return Err(self.err("Illegal trailing comma before end of object", comma));
                    }
                }
                _ => return Err(self.err("Expecting ',' delimiter", i)),
            }
        }
    }

    fn array(&mut self, at: usize) -> Result<(Value, usize), PyErr> {
        let mut items = Vec::new();
        let mut i = self.skip(at);
        if self.s.get(i) == Some(&']') {
            return Ok((Value::List(items), i + 1));
        }
        loop {
            let (value, end) = self.value(i)?;
            items.push(value);
            i = self.skip(end);
            match self.s.get(i) {
                Some(']') => return Ok((Value::List(items), i + 1)),
                Some(',') => {
                    let comma = i;
                    i = self.skip(i + 1);
                    if self.s.get(i) == Some(&']') {
                        return Err(self.err("Illegal trailing comma before end of array", comma));
                    }
                }
                _ => return Err(self.err("Expecting ',' delimiter", i)),
            }
        }
    }
}
