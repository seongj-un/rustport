//! JavaScript behavior the converted program relies on, written by rustport
//! (the same file for every TypeScript conversion). Strings are measured,
//! padded, trimmed and compared the way JavaScript does it (UTF-16 code
//! units, the JavaScript whitespace set); numbers print like `String(n)`;
//! JSON prints like `JSON.stringify`; the process functions stand in for
//! `process.argv`, `process.stdout.write` and `process.exitCode`.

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
    // Shortest digits that read back as `n`, as JavaScript picks them.
    let scientific = format!("{:e}", n.abs());
    let (mantissa, exponent) = scientific
        .split_once('e')
        .expect("`{:e}` always writes an exponent");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let point = exponent.parse::<i32>().expect("a decimal exponent") + 1;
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

fn pad(s: &str, width: usize, fill: &str) -> String {
    let have = len(s);
    if have >= width || fill.is_empty() {
        return String::new();
    }
    let units: Vec<u16> = fill.encode_utf16().cycle().take(width - have).collect();
    String::from_utf16_lossy(&units)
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
        String::from_utf16_lossy(&units[from..to])
    }
}

/// `JSON.stringify(s)` for a string: the quoted, escaped form.
pub fn json_quote(s: &str) -> String {
    serde_json::to_string(s).expect("strings always serialize")
}

// ------------------------------------------------------------------- JSON

/// `JSON.stringify(value, null, indent)`; `indent` 0 is the compact form.
/// `None` fields marked to be skipped are left out like `undefined`; other
/// `None` values are `null`; numbers print like [`number_to_string`] and
/// non-finite numbers as `null`.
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
            for (i, (key, item)) in map.iter().enumerate() {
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

/// `JSON.parse(text)`. The error is a `SyntaxError` worded like Node's
/// (V8) for the common cases: empty or cut-off input, a stray token, a key
/// that is not a string, text after the value. Other errors keep the same
/// forms with serde_json's position, which can differ from V8's.
pub fn json_parse(text: &str) -> Result<serde_json::Value, JsError> {
    serde_json::from_str(text).map_err(|e| JsError::new("SyntaxError", &json_error(text, &e)))
}

fn json_error(text: &str, e: &serde_json::Error) -> String {
    if e.classify() == serde_json::error::Category::Eof {
        return "Unexpected end of JSON input".to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    // serde_json's line and column (1-based, the column counts bytes) to a
    // character position.
    let line_start: usize = text
        .split_inclusive('\n')
        .take(e.line().saturating_sub(1))
        .map(|l| l.chars().count())
        .sum();
    let line_text = text
        .split('\n')
        .nth(e.line().saturating_sub(1))
        .unwrap_or("");
    let column_chars = line_text
        .char_indices()
        .take_while(|(i, _)| *i < e.column().saturating_sub(1))
        .count();
    let pos = (line_start + column_chars).min(chars.len().saturating_sub(1));
    let at = format!(
        "at position {pos} (line {} column {})",
        e.line(),
        column_chars + 1
    );
    let message = e.to_string();
    if message.starts_with("trailing characters") {
        return format!("Unexpected non-whitespace character after JSON {at}");
    }
    if message.starts_with("key must be a string") {
        return format!("Expected property name or '}}' in JSON {at}");
    }
    // `Unexpected token 'x', "<text>" is not valid JSON`, with 10
    // characters on each side of the token when the text is long.
    let token = chars.get(pos).copied().unwrap_or(' ');
    let context = if chars.len() <= 20 {
        format!("\"{text}\"")
    } else {
        let from = pos.saturating_sub(10);
        let to = (pos + 10).min(chars.len());
        format!(
            "{}\"{}\"{}",
            if from > 0 { "..." } else { "" },
            chars[from..to].iter().collect::<String>(),
            if to < chars.len() { "..." } else { "" }
        )
    };
    format!("Unexpected token '{token}', {context} is not valid JSON")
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

// ---------------------------------------------------------------- process

static EXIT_CODE: AtomicI32 = AtomicI32::new(0);

/// `process.argv`: `["node", "<script>", ...arguments]`, so `.slice(2)` is
/// the arguments as in Node. Arguments that are not UTF-8 are converted
/// lossily.
pub fn argv() -> Vec<String> {
    let mut all = vec!["node".to_string(), "main".to_string()];
    all.extend(
        std::env::args_os()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned()),
    );
    all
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
    } else {
        std::fs::DirBuilder::new()
            .recursive(recursive)
            .mode(mode.unwrap_or(0o777))
            .create(path)
    };
    made.map_err(|e| node_io_error(e, path, "mkdir"))
}

/// `fs.existsSync(path)`.
pub fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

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
