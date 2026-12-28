//! Go's `fmt.Fscan`, `Fscanln` and `Fscanf` on `os.Stdin` or a
//! `bufio.Reader`, and `Sscan`, `Sscanln` and `Sscanf` on a string: Go's own
//! scanner (`fmt/scan.go`), step by step, with its error texts and what it
//! leaves unread. `fmt.Scan(&n)` is `fmt.Fscan(os.Stdin, &n)`, in Go too.
//!
//! A call on `os.Stdin` reads byte by byte and loses the one character it
//! read too far (`5,6` read by two calls gives 5 and 6); a `bufio.Reader`
//! gets it back. Input that is not UTF-8 is read as U+FFFD, one for each bad
//! byte, as Go reads it.

use super::Ptr;
use super::bufio;
use super::errors::{self, Error};
use super::io::{self, Reader as IoReader};
use super::os;
use super::strconv;
use super::unicode::to_char;
use super::utf8;

const EOF: i32 = -1;
const NL: i32 = '\n' as i32;
const CR: i32 = '\r' as i32;
const HUGE_WID: i64 = 1 << 30;

/// A variable that `fmt.Fscan` and the others read into: every integer and
/// float type, `bool`, `String`, `Vec<u8>` and a `go::Ptr` to one of them. A
/// defined type gives its own value (`&mut level.0`).
pub trait Target {
    /// Reads one value as `verb` says (`v` without a format).
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error>;
}

/// What `fmt.Fscan` and the others read from: `os.Stdin` or a
/// `bufio.Reader`.
pub trait Source {
    fn scan_with(&mut self, read: &mut dyn FnMut(&mut dyn Runes));
}

/// Go's `io.RuneScanner`, as the scanner uses it.
pub trait Runes {
    /// The next character; `io.EOF` at the end.
    fn next_rune(&mut self) -> Result<i32, Error>;
    /// Puts the last one back.
    fn unread_rune(&mut self);
}

/// `fmt.Fscan(reader, &name, &age)` is `go::fmt::fscan(&mut reader, &mut
/// [&mut name, &mut age])`: values between spaces and newlines. Gives how
/// many were read and Go's error. A value that is not read keeps what it
/// had. When Rust cannot lend two targets at once (`&xs[i], &xs[j]`), read
/// into locals in one call and assign them after it: two calls are not the
/// same.
pub fn fscan<S: Source + ?Sized>(
    r: &mut S,
    targets: &mut [&mut dyn Target],
) -> (usize, Option<Error>) {
    let mut done = (0, None);
    r.scan_with(&mut |rs| done = Scan::new(rs, true, false).values(targets));
    done
}

/// `fmt.Fscanln(reader, &n)`: as [`fscan`], up to the end of the line, where
/// the values have to end. Without targets it takes `&mut []`.
pub fn fscanln<S: Source + ?Sized>(
    r: &mut S,
    targets: &mut [&mut dyn Target],
) -> (usize, Option<Error>) {
    let mut done = (0, None);
    r.scan_with(&mut |rs| done = Scan::new(rs, false, true).values(targets));
    done
}

/// `fmt.Fscanf(reader, "%d-%s", &n, &word)`: the format as Go has it.
pub fn fscanf<S: Source + ?Sized>(
    r: &mut S,
    format: &str,
    targets: &mut [&mut dyn Target],
) -> (usize, Option<Error>) {
    let mut done = (0, None);
    r.scan_with(&mut |rs| {
        done = Scan::new(rs, false, false).formatted(format.as_bytes(), targets);
    });
    done
}

/// `fmt.Sscan(text, &n)`.
pub fn sscan(text: &str, targets: &mut [&mut dyn Target]) -> (usize, Option<Error>) {
    fscan(&mut Text(text.as_bytes()), targets)
}

/// `fmt.Sscanln(text, &n)`.
pub fn sscanln(text: &str, targets: &mut [&mut dyn Target]) -> (usize, Option<Error>) {
    fscanln(&mut Text(text.as_bytes()), targets)
}

/// `fmt.Sscanf(text, "%d", &n)`.
pub fn sscanf(text: &str, format: &str, targets: &mut [&mut dyn Target]) -> (usize, Option<Error>) {
    fscanf(&mut Text(text.as_bytes()), format, targets)
}

// The string of fmt.Sscan (`stringReader`).
struct Text<'a>(&'a [u8]);

impl IoReader for Text<'_> {
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<Error>) {
        let n = p.len().min(self.0.len());
        p[..n].copy_from_slice(&self.0[..n]);
        self.0 = &self.0[n..];
        (n, if n == 0 { Some(io::eof()) } else { None })
    }
}

impl Source for Text<'_> {
    fn scan_with(&mut self, read: &mut dyn FnMut(&mut dyn Runes)) {
        read(&mut ByteRunes::new(self));
    }
}

impl Source for os::File {
    fn scan_with(&mut self, read: &mut dyn FnMut(&mut dyn Runes)) {
        read(&mut ByteRunes::new(self));
    }
}

impl<R: IoReader> Source for bufio::Reader<R> {
    fn scan_with(&mut self, read: &mut dyn FnMut(&mut dyn Runes)) {
        read(&mut BufferedRunes { r: self, last: 0 });
    }
}

impl<S: Source + ?Sized> Source for &mut S {
    fn scan_with(&mut self, read: &mut dyn FnMut(&mut dyn Runes)) {
        (**self).scan_with(read);
    }
}

// A bufio.Reader, which can put its last character back.
struct BufferedRunes<'a, R: IoReader> {
    r: &'a mut bufio::Reader<R>,
    // The bytes of the last character.
    last: usize,
}

impl<R: IoReader> Runes for BufferedRunes<'_, R> {
    fn next_rune(&mut self) -> Result<i32, Error> {
        let (r, size, err) = self.r.read_rune();
        self.last = size;
        match err {
            None => Ok(r),
            Some(e) => Err(e),
        }
    }

    fn unread_rune(&mut self) {
        self.r.unread(self.last);
        self.last = 0;
    }
}

// Go's readRune: characters from a reader that cannot put one back. What it
// holds is lost when the call is done.
struct ByteRunes<'a> {
    r: &'a mut dyn IoReader,
    // The bytes after a bad one, read again.
    pending: Vec<u8>,
    // The next character when it is 0 or more, else `!` of the last one.
    peek: i32,
}

impl<'a> ByteRunes<'a> {
    fn new(r: &'a mut dyn IoReader) -> ByteRunes<'a> {
        ByteRunes {
            r,
            pending: Vec::new(),
            peek: -1,
        }
    }

    fn read_byte(&mut self) -> Result<u8, Error> {
        if !self.pending.is_empty() {
            return Ok(self.pending.remove(0));
        }
        let mut one = [0u8; 1];
        loop {
            match self.r.read(&mut one) {
                (0, Some(e)) => return Err(e),
                (0, None) => {}
                _ => return Ok(one[0]),
            }
        }
    }
}

impl Runes for ByteRunes<'_> {
    fn next_rune(&mut self) -> Result<i32, Error> {
        if self.peek >= 0 {
            let r = self.peek;
            self.peek = !r;
            return Ok(r);
        }
        let mut buf = vec![self.read_byte()?];
        while !utf8::full_rune(&buf) {
            match self.read_byte() {
                Ok(b) => buf.push(b),
                Err(e) if e == io::eof() => break,
                Err(e) => return Err(e),
            }
        }
        let (r, size) = utf8::decode_rune(&buf);
        self.pending.extend_from_slice(&buf[size..]);
        self.peek = !r;
        Ok(r)
    }

    fn unread_rune(&mut self) {
        if self.peek < 0 {
            self.peek = !self.peek;
        }
    }
}

/// One call of `fmt.Fscan` or the others while it reads.
pub struct Scan<'a> {
    rs: &'a mut dyn Runes,
    // The characters of the value that is read.
    buf: Vec<u8>,
    // Characters read so far, and the most there may be for this value (the
    // width in `%5s`).
    count: i64,
    limit: i64,
    at_eof: bool,
    nl_is_space: bool,
    nl_is_end: bool,
}

// fmt's own isSpace (Unicode White_Space).
fn is_space(r: i32) -> bool {
    matches!(
        r,
        0x09..=0x0D
            | 0x20
            | 0x85
            | 0xA0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
    )
}

fn has(set: &str, r: i32) -> bool {
    set.chars().any(|c| c as i32 == r)
}

const BINARY: &str = "01";
const OCTAL: &str = "01234567";
const DECIMAL: &str = "0123456789";
const HEX: &str = "0123456789aAbBcCdDeEfF";
const BINARY_: &str = "01_";
const OCTAL_: &str = "01234567_";
const DECIMAL_: &str = "0123456789_";
const HEX_: &str = "0123456789aAbBcCdDeEfF_";
const FLOAT_VERBS: &str = "beEfFgGv";

impl<'a> Scan<'a> {
    fn new(rs: &'a mut dyn Runes, nl_is_space: bool, nl_is_end: bool) -> Scan<'a> {
        Scan {
            rs,
            buf: Vec::new(),
            count: 0,
            limit: HUGE_WID,
            at_eof: false,
            nl_is_space,
            nl_is_end,
        }
    }

    // The next character, or EOF.
    fn get(&mut self) -> Result<i32, Error> {
        if self.at_eof || self.count >= self.limit {
            return Ok(EOF);
        }
        match self.rs.next_rune() {
            Ok(r) => {
                self.count += 1;
                if self.nl_is_end && r == NL {
                    self.at_eof = true;
                }
                Ok(r)
            }
            Err(e) if e == io::eof() => {
                self.at_eof = true;
                Ok(EOF)
            }
            Err(e) => Err(e),
        }
    }

    fn must_get(&mut self) -> Result<i32, Error> {
        match self.get()? {
            EOF => Err(io::err_unexpected_eof()),
            r => Ok(r),
        }
    }

    fn unread(&mut self) {
        self.rs.unread_rune();
        self.at_eof = false;
        self.count -= 1;
    }

    fn skip_space(&mut self) -> Result<(), Error> {
        loop {
            let r = self.get()?;
            if r == EOF {
                return Ok(());
            }
            if r == CR && self.peek("\n")? {
                continue;
            }
            if r == NL {
                if self.nl_is_space {
                    continue;
                }
                return Err(errors::new("unexpected newline"));
            }
            if !is_space(r) {
                self.unread();
                return Ok(());
            }
        }
    }

    fn push(&mut self, r: i32) {
        utf8::append_rune(&mut self.buf, r);
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.buf).into_owned()
    }

    // Reads the next character when it is one of `ok`, into the value when
    // `keep` says so. Another one stays read without `keep`, as in Go.
    fn consume(&mut self, ok: &str, keep: bool) -> Result<bool, Error> {
        let r = self.get()?;
        if r == EOF {
            return Ok(false);
        }
        if has(ok, r) {
            if keep {
                self.push(r);
            }
            return Ok(true);
        }
        if keep {
            self.unread();
        }
        Ok(false)
    }

    fn accept(&mut self, ok: &str) -> Result<bool, Error> {
        self.consume(ok, true)
    }

    fn peek(&mut self, ok: &str) -> Result<bool, Error> {
        let r = self.get()?;
        if r != EOF {
            self.unread();
        }
        Ok(has(ok, r))
    }

    fn not_eof(&mut self) -> Result<(), Error> {
        if self.get()? == EOF {
            return Err(io::eof());
        }
        self.unread();
        Ok(())
    }

    fn check_verb(&self, verb: i32, ok: &str, ty: &str) -> Result<(), Error> {
        if has(ok, verb) {
            return Ok(());
        }
        Err(errors::new(&format!(
            "bad verb '%{}' for {ty}",
            to_char(verb)
        )))
    }

    fn boolean(&mut self, verb: i32) -> Result<bool, Error> {
        self.skip_space()?;
        self.not_eof()?;
        self.check_verb(verb, "tv", "boolean")?;
        let bad = || Err(errors::new("syntax error scanning boolean"));
        match to_char(self.get()?) {
            '1' => Ok(true),
            't' | 'T' => {
                if self.accept("rR")? && (!self.accept("uU")? || !self.accept("eE")?) {
                    return bad();
                }
                Ok(true)
            }
            'f' | 'F' => {
                if self.accept("aA")?
                    && (!self.accept("lL")? || !self.accept("sS")? || !self.accept("eE")?)
                {
                    return bad();
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    fn base(&self, verb: i32) -> Result<(i64, &'static str), Error> {
        self.check_verb(verb, "bdoUxXv", "integer")?;
        Ok(match to_char(verb) {
            'b' => (2, BINARY),
            'o' => (8, OCTAL),
            'x' | 'X' | 'U' => (16, HEX),
            _ => (10, DECIMAL),
        })
    }

    fn number(&mut self, digits: &str, have_digits: bool) -> Result<String, Error> {
        if !have_digits {
            self.not_eof()?;
            if !self.accept(digits)? {
                return Err(errors::new("expected integer"));
            }
        }
        while self.accept(digits)? {}
        Ok(self.text())
    }

    // `%c`: the next character, whatever it is.
    fn rune(&mut self, bits: u32) -> Result<i64, Error> {
        self.not_eof()?;
        let r = self.get()?;
        let shift = 64 - bits;
        if (i64::from(r) << shift) >> shift != i64::from(r) {
            return Err(errors::new(&format!(
                "overflow on character value {}",
                to_char(r)
            )));
        }
        Ok(i64::from(r))
    }

    // `%v`: `0x1f`, `0b101`, `0o17` and `017` say their base.
    fn base_prefix(&mut self) -> Result<(i64, &'static str, bool), Error> {
        if !self.peek("0")? {
            return Ok((0, DECIMAL_, false));
        }
        self.accept("0")?;
        for (letter, digits) in [("bB", BINARY_), ("oO", OCTAL_), ("xX", HEX_)] {
            if self.peek(letter)? {
                self.consume(letter, true)?;
                return Ok((0, digits, true));
            }
        }
        Ok((0, OCTAL_, true))
    }

    // The digits of an integer and their base.
    fn integer(&mut self, verb: i32, signed: bool) -> Result<(String, i64), Error> {
        self.skip_space()?;
        self.not_eof()?;
        let (mut base, mut digits) = self.base(verb)?;
        let mut have_digits = false;
        if verb == 'U' as i32 {
            if !self.consume("U", false)? || !self.consume("+", false)? {
                return Err(errors::new("bad unicode format "));
            }
        } else {
            if signed {
                self.accept("+-")?;
            }
            if verb == 'v' as i32 {
                (base, digits, have_digits) = self.base_prefix()?;
            }
        }
        Ok((self.number(digits, have_digits)?, base))
    }

    fn signed(&mut self, verb: i32, bits: u32) -> Result<i64, Error> {
        if verb == 'c' as i32 {
            return self.rune(bits);
        }
        let (text, base) = self.integer(verb, true)?;
        let i = strconv::parse_int(&text, base, 64)?;
        let shift = 64 - bits;
        if (i << shift) >> shift != i {
            return Err(errors::new(&format!("integer overflow on token {text}")));
        }
        Ok(i)
    }

    fn unsigned(&mut self, verb: i32, bits: u32) -> Result<u64, Error> {
        if verb == 'c' as i32 {
            return Ok(self.rune(bits)? as u64);
        }
        let (text, base) = self.integer(verb, false)?;
        let i = strconv::parse_uint(&text, base, 64)?;
        let shift = 64 - bits;
        if (i << shift) >> shift != i {
            return Err(errors::new(&format!(
                "unsigned integer overflow on token {text}"
            )));
        }
        Ok(i)
    }

    fn float(&mut self, verb: i32, bits: i64) -> Result<f64, Error> {
        self.check_verb(verb, FLOAT_VERBS, &format!("float{bits}"))?;
        self.skip_space()?;
        self.not_eof()?;
        let text = self.float_text()?;
        float_of(&text, bits)
    }

    fn float_text(&mut self) -> Result<String, Error> {
        if self.accept("nN")? && self.accept("aA")? && self.accept("nN")? {
            return Ok(self.text());
        }
        self.accept("+-")?;
        if self.accept("iI")? && self.accept("nN")? && self.accept("fF")? {
            return Ok(self.text());
        }
        let (mut digits, mut exponent) = (DECIMAL_, "eEpP");
        if self.accept("0")? && self.accept("xX")? {
            (digits, exponent) = (HEX_, "pP");
        }
        while self.accept(digits)? {}
        if self.accept(".")? {
            while self.accept(digits)? {}
        }
        if self.accept(exponent)? {
            self.accept("+-")?;
            while self.accept(DECIMAL_)? {}
        }
        Ok(self.text())
    }

    // The bytes of a string: `%x` may give any.
    fn string(&mut self, verb: i32) -> Result<Vec<u8>, Error> {
        self.check_verb(verb, "svqxX", "string")?;
        self.skip_space()?;
        self.not_eof()?;
        match to_char(verb) {
            'q' => self.quoted(),
            'x' | 'X' => self.hex_bytes(),
            _ => {
                loop {
                    let r = self.get()?;
                    if r == EOF {
                        break;
                    }
                    if is_space(r) {
                        self.unread();
                        break;
                    }
                    self.push(r);
                }
                Ok(std::mem::take(&mut self.buf))
            }
        }
    }

    fn quoted(&mut self) -> Result<Vec<u8>, Error> {
        self.not_eof()?;
        match to_char(self.get()?) {
            '`' => loop {
                let r = self.must_get()?;
                if r == '`' as i32 {
                    return Ok(std::mem::take(&mut self.buf));
                }
                self.push(r);
            },
            '"' => {
                self.push('"' as i32);
                loop {
                    let r = self.must_get()?;
                    self.push(r);
                    if r == '\\' as i32 {
                        let escaped = self.must_get()?;
                        self.push(escaped);
                    } else if r == '"' as i32 {
                        break;
                    }
                }
                strconv::unquote(&self.text()).map(String::into_bytes)
            }
            _ => Err(errors::new("expected quoted string")),
        }
    }

    fn hex_bytes(&mut self) -> Result<Vec<u8>, Error> {
        let digit = |r: i32| to_char(r).to_digit(16).map(|d| d as u8);
        self.not_eof()?;
        loop {
            let first = self.get()?;
            if first == EOF {
                break;
            }
            let Some(high) = digit(first) else {
                self.unread();
                break;
            };
            let Some(low) = digit(self.must_get()?) else {
                return Err(errors::new("illegal hex digit"));
            };
            self.buf.push((high << 4) | low);
        }
        if self.buf.is_empty() {
            return Err(errors::new("no hex data for %x string"));
        }
        Ok(std::mem::take(&mut self.buf))
    }

    // Go's doScan.
    fn values(mut self, targets: &mut [&mut dyn Target]) -> (usize, Option<Error>) {
        let mut n = 0;
        for target in targets.iter_mut() {
            self.buf.clear();
            if let Err(e) = target.read_value(&mut self, 'v' as i32) {
                return (n, Some(e));
            }
            n += 1;
        }
        if !self.nl_is_end {
            return (n, None);
        }
        loop {
            match self.get() {
                Ok(NL | EOF) => return (n, None),
                Ok(r) if is_space(r) => {}
                Ok(_) => return (n, Some(errors::new("expected newline"))),
                Err(e) => return (n, Some(e)),
            }
        }
    }

    // Go's advance: the input against the format up to its next verb. How
    // many bytes of the format it took, or None when they differ.
    fn advance(&mut self, format: &[u8]) -> Result<Option<usize>, Error> {
        let mut i = 0;
        while i < format.len() {
            let (mut c, mut w) = utf8::decode_rune(&format[i..]);
            if is_space(c) {
                let (mut newlines, mut trailing) = (0, false);
                while is_space(c) && i < format.len() {
                    if c == NL {
                        newlines += 1;
                    }
                    trailing = c != NL;
                    i += w;
                    (c, w) = utf8::decode_rune(&format[i..]);
                }
                for _ in 0..newlines {
                    let mut r = self.get()?;
                    while is_space(r) && r != NL {
                        r = self.get()?;
                    }
                    if r != NL && r != EOF {
                        return Err(errors::new("newline in format does not match input"));
                    }
                }
                if trailing {
                    let mut r = self.get()?;
                    if newlines == 0 {
                        if !is_space(r) && r != EOF {
                            return Err(errors::new("expected space in input to match format"));
                        }
                        if r == NL {
                            return Err(errors::new("newline in input does not match format"));
                        }
                    }
                    while is_space(r) && r != NL {
                        r = self.get()?;
                    }
                    if r != EOF {
                        self.unread();
                    }
                }
                continue;
            }
            if c == '%' as i32 {
                if i + w == format.len() {
                    return Err(errors::new("missing verb: % at end of format string"));
                }
                if format[i + w] != b'%' {
                    return Ok(Some(i));
                }
                i += w;
            }
            if self.must_get()? != c {
                self.unread();
                return Ok(None);
            }
            i += w;
        }
        Ok(Some(i))
    }

    // Go's doScanf.
    fn formatted(
        mut self,
        format: &[u8],
        targets: &mut [&mut dyn Target],
    ) -> (usize, Option<Error>) {
        let mut n = 0;
        let err = self.by_format(format, targets, &mut n).err();
        (n, err)
    }

    fn by_format(
        &mut self,
        format: &[u8],
        targets: &mut [&mut dyn Target],
        n: &mut usize,
    ) -> Result<(), Error> {
        let mut i = 0;
        while i < format.len() {
            let taken = self.advance(&format[i..])?;
            if let Some(w @ 1..) = taken {
                i += w;
                continue;
            }
            if format[i] != b'%' {
                if taken.is_none() {
                    return Err(errors::new("input does not match format"));
                }
                break;
            }
            let (wid, at) = width(format, i + 1);
            let (c, w) = utf8::decode_rune(&format[at..]);
            i = at + w;
            if c != 'c' as i32 {
                self.skip_space()?;
            }
            if c == '%' as i32 {
                self.skip_space()?;
                self.not_eof()?;
                if !self.accept("%")? {
                    return Err(errors::new("missing literal %"));
                }
                continue;
            }
            self.limit = HUGE_WID.min(self.count + wid);
            let Some(target) = targets.get_mut(*n) else {
                return Err(errors::new(&format!(
                    "too few operands for format '%{}'",
                    String::from_utf8_lossy(&format[at..])
                )));
            };
            self.buf.clear();
            target.read_value(self, c)?;
            *n += 1;
            self.limit = HUGE_WID;
        }
        if *n < targets.len() {
            return Err(errors::new("too many operands"));
        }
        Ok(())
    }
}

// Go's parsenum on a format: the width that starts at `start`, and where
// the verb is. The last byte is never a digit of it.
fn width(format: &[u8], start: usize) -> (i64, usize) {
    let end = format.len() - 1;
    let (mut num, mut i) = (0, start);
    while i < end && format[i].is_ascii_digit() {
        if num > 1_000_000 {
            return (HUGE_WID, end);
        }
        num = num * 10 + i64::from(format[i] - b'0');
        i += 1;
    }
    if i == start {
        return (HUGE_WID, start);
    }
    (num, i)
}

// Go's convertFloat: `1.5p3` is 12, which strconv.ParseFloat does not read.
fn float_of(text: &str, bits: i64) -> Result<f64, Error> {
    let Some(p) = text.find('p').filter(|_| !text.contains(['x', 'X'])) else {
        return strconv::parse_float(text, bits);
    };
    // The whole text goes into the error.
    let whole = |e: Error| match e.downcast_ref::<strconv::NumError>() {
        Some(inner) => {
            let mut inner = inner.clone();
            inner.num = text.to_string();
            Error::new(inner)
        }
        None => e,
    };
    let f = strconv::parse_float(&text[..p], bits).map_err(whole)?;
    let exp = strconv::atoi(&text[p + 1..]).map_err(whole)?;
    Ok(ldexp(f, exp))
}

// math.Ldexp(frac, exp): frac * 2**exp.
fn ldexp(frac: f64, exp: i64) -> f64 {
    if frac == 0.0 || !frac.is_finite() {
        return frac;
    }
    let (x, mut exp) = if frac.abs() < f64::MIN_POSITIVE {
        (frac * (1u64 << 52) as f64, exp.wrapping_sub(52))
    } else {
        (frac, exp)
    };
    let bits = x.to_bits();
    exp = exp.wrapping_add(((bits >> 52) & 0x7FF) as i64 - 1023);
    if exp < -1075 {
        return 0f64.copysign(frac);
    }
    if exp > 1023 {
        return f64::INFINITY.copysign(frac);
    }
    let mut m = 1.0;
    if exp < -1022 {
        exp += 53;
        m = 1.0 / (1u64 << 53) as f64;
    }
    m * f64::from_bits((bits & !(0x7FF << 52)) | (((exp + 1023) as u64) << 52))
}

macro_rules! integers {
    ($method:ident: $($ty:ty),*) => {$(
        impl Target for $ty {
            fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
                *self = s.$method(verb, <$ty>::BITS)? as $ty;
                Ok(())
            }
        }
    )*};
}

integers!(signed: i8, i16, i32);
integers!(unsigned: u8, u16, u32);

impl Target for i64 {
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
        *self = s.signed(verb, 64)?;
        Ok(())
    }
}

impl Target for u64 {
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
        *self = s.unsigned(verb, 64)?;
        Ok(())
    }
}

impl Target for bool {
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
        *self = s.boolean(verb)?;
        Ok(())
    }
}

impl Target for f32 {
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
        *self = s.float(verb, 32)? as f32;
        Ok(())
    }
}

impl Target for f64 {
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
        *self = s.float(verb, 64)?;
        Ok(())
    }
}

impl Target for String {
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
        *self = String::from_utf8_lossy(&s.string(verb)?).into_owned();
        Ok(())
    }
}

impl Target for Vec<u8> {
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
        *self = s.string(verb)?;
        Ok(())
    }
}

impl<T: Target> Target for Ptr<T> {
    fn read_value(&mut self, s: &mut Scan<'_>, verb: i32) -> Result<(), Error> {
        self.borrow_mut().read_value(s, verb)
    }
}
