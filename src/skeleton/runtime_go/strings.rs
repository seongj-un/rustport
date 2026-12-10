//! Go's `strings`. Positions are byte offsets as `i64` (Go's `int`), -1
//! when not found; runes are `i32` and classes come from `go::unicode`.

use super::errors::Error;
use super::io::{Reader as IoReader, Writer};
use super::unicode;

fn idx(o: Option<usize>) -> i64 {
    o.map_or(-1, |i| i as i64)
}

/// `strings.Compare(a, b)`: -1, 0 or 1, bytewise.
pub fn compare(a: &str, b: &str) -> i64 {
    match a.as_bytes().cmp(b.as_bytes()) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

/// `strings.Contains(s, substr)`.
pub fn contains(s: &str, substr: &str) -> bool {
    s.contains(substr)
}

/// `strings.ContainsAny(s, chars)`.
pub fn contains_any(s: &str, chars: &str) -> bool {
    index_any(s, chars) >= 0
}

/// `strings.ContainsRune(s, r)`.
pub fn contains_rune(s: &str, r: i32) -> bool {
    index_rune(s, r) >= 0
}

/// `strings.Count(s, substr)`: non-overlapping; `RuneCount(s) + 1` for
/// an empty `substr`.
pub fn count(s: &str, substr: &str) -> i64 {
    if substr.is_empty() {
        return s.chars().count() as i64 + 1;
    }
    s.matches(substr).count() as i64
}

/// `strings.Cut(s, sep)`: before, after, found.
pub fn cut(s: &str, sep: &str) -> (String, String, bool) {
    match s.find(sep) {
        Some(i) => (s[..i].to_string(), s[i + sep.len()..].to_string(), true),
        None => (s.to_string(), String::new(), false),
    }
}

/// `strings.EqualFold(s, t)`: equal under simple Unicode case folding.
pub fn equal_fold(s: &str, t: &str) -> bool {
    let mut a = s.chars();
    let mut b = t.chars();
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                let (x, y) = (x as i32, y as i32);
                if x == y
                    || unicode::to_lower(x) == unicode::to_lower(y)
                    || unicode::to_upper(x) == unicode::to_upper(y)
                {
                    continue;
                }
                return false;
            }
            _ => return false,
        }
    }
}

/// `strings.Fields(s)`: the runs of non-space runes (`unicode.IsSpace`).
pub fn fields(s: &str) -> Vec<String> {
    fields_func(s, unicode::is_space)
}

/// `strings.FieldsFunc(s, f)`: the runs of runes for which `f` is false.
pub fn fields_func(s: &str, f: impl Fn(i32) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in s.char_indices() {
        if f(c as i32) {
            if let Some(st) = start.take() {
                out.push(s[st..i].to_string());
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(st) = start {
        out.push(s[st..].to_string());
    }
    out
}

/// `strings.HasPrefix(s, prefix)`.
pub fn has_prefix(s: &str, prefix: &str) -> bool {
    s.starts_with(prefix)
}

/// `strings.HasSuffix(s, suffix)`.
pub fn has_suffix(s: &str, suffix: &str) -> bool {
    s.ends_with(suffix)
}

/// `strings.Index(s, substr)`.
pub fn index(s: &str, substr: &str) -> i64 {
    idx(s.find(substr))
}

/// `strings.LastIndex(s, substr)`.
pub fn last_index(s: &str, substr: &str) -> i64 {
    idx(s.rfind(substr))
}

/// `strings.IndexAny(s, chars)`.
pub fn index_any(s: &str, chars: &str) -> i64 {
    idx(s
        .char_indices()
        .find(|(_, c)| chars.contains(*c))
        .map(|(i, _)| i))
}

/// `strings.IndexByte(s, c)`.
pub fn index_byte(s: &str, c: u8) -> i64 {
    idx(s.bytes().position(|b| b == c))
}

/// `strings.IndexRune(s, r)`: -1 for an invalid rune.
pub fn index_rune(s: &str, r: i32) -> i64 {
    if !super::utf8::valid_rune(r) {
        return -1;
    }
    let c = unicode::to_char(r);
    idx(s.find(c))
}

/// `strings.Join(elems, sep)`.
pub fn join<S: AsRef<str>>(elems: &[S], sep: &str) -> String {
    let parts: Vec<&str> = elems.iter().map(AsRef::as_ref).collect();
    parts.join(sep)
}

/// `strings.Map(mapping, s)`: each rune mapped; dropped when the mapping
/// gives a negative value.
pub fn map(mapping: impl Fn(i32) -> i32, s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let r = mapping(c as i32);
        if r >= 0 {
            out.push(unicode::to_char(r));
        }
    }
    out
}

/// `strings.Repeat(s, count)`; panics on a negative count as Go does.
pub fn repeat(s: &str, count: i64) -> String {
    if count < 0 {
        panic!("strings: negative Repeat count");
    }
    s.repeat(count as usize)
}

/// `strings.Replace(s, old, new, n)`: the first `n` (all when negative);
/// an empty `old` matches at the start and after each rune.
pub fn replace(s: &str, old: &str, new: &str, n: i64) -> String {
    if old == new || n == 0 {
        return s.to_string();
    }
    let matches = if old.is_empty() {
        s.chars().count() as i64 + 1
    } else {
        s.matches(old).count() as i64
    };
    if matches == 0 {
        return s.to_string();
    }
    let n = if n < 0 || matches < n { matches } else { n };
    let mut out = String::with_capacity(s.len() + (n as usize) * new.len());
    let mut start = 0usize;
    for i in 0..n {
        let mut j = start;
        if old.is_empty() {
            if i > 0 {
                j += s[start..].chars().next().map_or(0, char::len_utf8);
            }
        } else {
            j += s[start..].find(old).unwrap_or(0);
        }
        out.push_str(&s[start..j]);
        out.push_str(new);
        start = j + old.len();
    }
    out.push_str(&s[start..]);
    out
}

/// `strings.ReplaceAll(s, old, new)`.
pub fn replace_all(s: &str, old: &str, new: &str) -> String {
    replace(s, old, new, -1)
}

/// Go's `genSplit`: `sep_save` bytes of the separator kept with each
/// part, at most `n` parts (all when negative).
fn gen_split(s: &str, sep: &str, sep_save: usize, n: i64) -> Vec<String> {
    if n == 0 {
        return Vec::new();
    }
    if sep.is_empty() {
        // Split into runes, the last part holding the rest.
        let runes: Vec<(usize, char)> = s.char_indices().collect();
        let total = runes.len() as i64;
        let n = if n < 0 || n > total { total } else { n };
        let mut out = Vec::new();
        for (k, (i, c)) in runes.iter().enumerate() {
            if k as i64 == n - 1 {
                out.push(s[*i..].to_string());
                break;
            }
            out.push(c.to_string());
        }
        return out;
    }
    let n = if n < 0 {
        s.matches(sep).count() as i64 + 1
    } else {
        n
    };
    let mut out = Vec::new();
    let mut rest = s;
    while (out.len() as i64) < n - 1 {
        match rest.find(sep) {
            Some(m) => {
                out.push(rest[..m + sep_save].to_string());
                rest = &rest[m + sep.len()..];
            }
            None => break,
        }
    }
    out.push(rest.to_string());
    out
}

/// `strings.Split(s, sep)`: an empty `sep` splits into runes.
pub fn split(s: &str, sep: &str) -> Vec<String> {
    gen_split(s, sep, 0, -1)
}

/// `strings.SplitN(s, sep, n)`.
pub fn split_n(s: &str, sep: &str, n: i64) -> Vec<String> {
    gen_split(s, sep, 0, n)
}

/// `strings.SplitAfter(s, sep)`.
pub fn split_after(s: &str, sep: &str) -> Vec<String> {
    gen_split(s, sep, sep.len(), -1)
}

/// `strings.ToUpper(s)`: rune by rune (`unicode.ToUpper`).
pub fn to_upper(s: &str) -> String {
    map(unicode::to_upper, s)
}

/// `strings.ToLower(s)`.
pub fn to_lower(s: &str) -> String {
    map(unicode::to_lower, s)
}

/// `strings.TrimSpace(s)`.
pub fn trim_space(s: &str) -> String {
    trim_func(s, unicode::is_space)
}

/// `strings.TrimFunc(s, f)`.
pub fn trim_func(s: &str, f: impl Fn(i32) -> bool) -> String {
    s.trim_matches(|c: char| f(c as i32)).to_string()
}

/// `strings.Trim(s, cutset)`.
pub fn trim(s: &str, cutset: &str) -> String {
    s.trim_matches(|c: char| cutset.contains(c)).to_string()
}

/// `strings.TrimLeft(s, cutset)`.
pub fn trim_left(s: &str, cutset: &str) -> String {
    s.trim_start_matches(|c: char| cutset.contains(c))
        .to_string()
}

/// `strings.TrimRight(s, cutset)`.
pub fn trim_right(s: &str, cutset: &str) -> String {
    s.trim_end_matches(|c: char| cutset.contains(c)).to_string()
}

/// `strings.TrimPrefix(s, prefix)`.
pub fn trim_prefix(s: &str, prefix: &str) -> String {
    s.strip_prefix(prefix).unwrap_or(s).to_string()
}

/// `strings.TrimSuffix(s, suffix)`.
pub fn trim_suffix(s: &str, suffix: &str) -> String {
    s.strip_suffix(suffix).unwrap_or(s).to_string()
}

/// `strings.Builder`.
#[derive(Debug, Default, Clone)]
pub struct Builder {
    buf: Vec<u8>,
}

impl Builder {
    pub fn new() -> Builder {
        Builder::default()
    }

    /// `b.String()`.
    pub fn string(&self) -> String {
        String::from_utf8_lossy(&self.buf).into_owned()
    }

    /// `b.Len()`: bytes written.
    pub fn len(&self) -> i64 {
        self.buf.len() as i64
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// `b.Reset()`.
    pub fn reset(&mut self) {
        self.buf.clear();
    }

    /// `b.Grow(n)`.
    pub fn grow(&mut self, n: i64) {
        if n < 0 {
            panic!("strings.Builder.Grow: negative count");
        }
        self.buf.reserve(n as usize);
    }

    /// `b.WriteByte(c)`: never fails.
    pub fn write_byte(&mut self, c: u8) -> Result<(), Error> {
        self.buf.push(c);
        Ok(())
    }

    /// `b.WriteRune(r)`.
    pub fn write_rune(&mut self, r: i32) -> (usize, Option<Error>) {
        let before = self.buf.len();
        super::utf8::append_rune(&mut self.buf, r);
        (self.buf.len() - before, None)
    }

    /// `b.WriteString(s)`: never fails.
    pub fn write_string(&mut self, s: &str) -> (usize, Option<Error>) {
        self.buf.extend_from_slice(s.as_bytes());
        (s.len(), None)
    }
}

impl Writer for Builder {
    fn write(&mut self, p: &[u8]) -> (usize, Option<Error>) {
        self.buf.extend_from_slice(p);
        (p.len(), None)
    }
}

impl std::fmt::Display for Builder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}

/// `strings.Reader`: reads a string.
#[derive(Debug, Clone)]
pub struct Reader {
    s: Vec<u8>,
    i: usize,
}

/// `strings.NewReader(s)`.
pub fn new_reader(s: &str) -> Reader {
    Reader {
        s: s.as_bytes().to_vec(),
        i: 0,
    }
}

impl Reader {
    /// `r.Len()`: bytes not yet read.
    pub fn len(&self) -> i64 {
        (self.s.len() - self.i) as i64
    }

    pub fn is_empty(&self) -> bool {
        self.i >= self.s.len()
    }
}

impl IoReader for Reader {
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<Error>) {
        if self.i >= self.s.len() {
            return (0, Some(super::io::eof()));
        }
        let n = p.len().min(self.s.len() - self.i);
        p[..n].copy_from_slice(&self.s[self.i..self.i + n]);
        self.i += n;
        (n, None)
    }
}
