//! Go's `bufio`: `Scanner` (Go's own `Scan` loop: 4096-byte start, the
//! buffer doubling to the token limit, `bufio.Scanner: token too long`),
//! `Reader.ReadString` and `ReadRune`, and `Writer` with its 4096-byte
//! buffer. A `Writer` is not flushed when it is dropped or at `os.Exit`:
//! what it holds then is lost, as in Go.

use super::errors::{self, Error};
use super::io::{self, Reader as IoReader, Writer as IoWriter};
use super::utf8;

/// `bufio.MaxScanTokenSize`.
pub const MAX_SCAN_TOKEN_SIZE: usize = 64 * 1024;
const START_BUF_SIZE: usize = 4096;
const MAX_CONSECUTIVE_EMPTY_READS: usize = 100;
const DEFAULT_BUF_SIZE: usize = 4096;

/// `bufio.ErrTooLong`.
pub fn err_too_long() -> Error {
    errors::sentinel("bufio.ErrTooLong", "bufio.Scanner: token too long")
}

fn err_no_progress() -> Error {
    errors::sentinel(
        "io.ErrNoProgress",
        "multiple Read calls return no data or error",
    )
}

/// A split function of the scanner (`bufio.ScanLines` and the others).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum SplitFunc {
    ScanLines,
    ScanWords,
    ScanRunes,
}

/// `bufio.ScanLines`, for `scanner.Split(bufio.ScanLines)`.
pub const SCAN_LINES: SplitFunc = SplitFunc::ScanLines;
/// `bufio.ScanWords`.
pub const SCAN_WORDS: SplitFunc = SplitFunc::ScanWords;
/// `bufio.ScanRunes`.
pub const SCAN_RUNES: SplitFunc = SplitFunc::ScanRunes;

fn drop_cr(data: &[u8]) -> &[u8] {
    if data.last() == Some(&b'\r') {
        &data[..data.len() - 1]
    } else {
        data
    }
}

/// bufio's own `isSpace` (Unicode White_Space).
fn is_space(r: i32) -> bool {
    if r <= 0xFF {
        return matches!(r, 0x20 | 0x09..=0x0D | 0x85 | 0xA0);
    }
    if (0x2000..=0x200A).contains(&r) {
        return true;
    }
    matches!(r, 0x1680 | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}

/// One split step: how far to advance and the token, if any.
fn split(f: SplitFunc, data: &[u8], at_eof: bool) -> (usize, Option<(usize, usize)>) {
    match f {
        SplitFunc::ScanLines => {
            if at_eof && data.is_empty() {
                return (0, None);
            }
            if let Some(i) = data.iter().position(|&b| b == b'\n') {
                return (i + 1, Some((0, drop_cr(&data[..i]).len())));
            }
            if at_eof {
                return (data.len(), Some((0, drop_cr(data).len())));
            }
            (0, None)
        }
        SplitFunc::ScanWords => {
            let mut start = 0;
            while start < data.len() {
                let (r, w) = utf8::decode_rune(&data[start..]);
                if !is_space(r) {
                    break;
                }
                start += w;
            }
            let mut i = start;
            while i < data.len() {
                let (r, w) = utf8::decode_rune(&data[i..]);
                if is_space(r) {
                    return (i + w, Some((start, i)));
                }
                i += w;
            }
            if at_eof && data.len() > start {
                return (data.len(), Some((start, data.len())));
            }
            (start, None)
        }
        SplitFunc::ScanRunes => {
            if at_eof && data.is_empty() {
                return (0, None);
            }
            if data[0] < 0x80 {
                return (1, Some((0, 1)));
            }
            let (_, w) = utf8::decode_rune(data);
            if w > 1 {
                return (w, Some((0, w)));
            }
            if !at_eof && !utf8::full_rune(data) {
                return (0, None);
            }
            // An invalid byte: the token is U+FFFD (see `Scanner::bytes`).
            (1, Some((usize::MAX, 0)))
        }
    }
}

/// `bufio.Scanner`.
pub struct Scanner<R: IoReader> {
    r: R,
    split: SplitFunc,
    max_token_size: usize,
    token: Vec<u8>,
    buf: Vec<u8>,
    start: usize,
    end: usize,
    err: Option<Error>,
    empties: usize,
    scan_called: bool,
    done: bool,
    initial: usize,
}

/// `bufio.NewScanner(r)`.
pub fn new_scanner<R: IoReader>(r: R) -> Scanner<R> {
    Scanner::new(r)
}

impl<R: IoReader> Scanner<R> {
    pub fn new(r: R) -> Scanner<R> {
        Scanner {
            r,
            split: SplitFunc::ScanLines,
            max_token_size: MAX_SCAN_TOKEN_SIZE,
            token: Vec::new(),
            buf: Vec::new(),
            start: 0,
            end: 0,
            err: None,
            empties: 0,
            scan_called: false,
            done: false,
            initial: 0,
        }
    }

    /// `s.Buffer(make([]byte, 0, capacity), max)`: the first buffer's size
    /// and the token limit. Panics after the first `Scan`, as Go does.
    pub fn buffer(&mut self, capacity: usize, max: usize) {
        if self.scan_called {
            panic!("Buffer called after Scan");
        }
        self.initial = capacity;
        self.max_token_size = max;
    }

    /// `s.Split(f)`. Panics after the first `Scan`.
    pub fn split(&mut self, f: SplitFunc) {
        if self.scan_called {
            panic!("Split called after Scan");
        }
        self.split = f;
    }

    /// `s.Text()`.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.token).into_owned()
    }

    /// `s.Bytes()`.
    pub fn bytes(&self) -> Vec<u8> {
        self.token.clone()
    }

    /// `s.Err()`: `None` at a clean end of input.
    pub fn err(&self) -> Option<Error> {
        match &self.err {
            Some(e) if *e == io::eof() => None,
            other => other.clone(),
        }
    }

    fn set_err(&mut self, err: Error) {
        let replace = match &self.err {
            None => true,
            Some(e) => *e == io::eof(),
        };
        if replace {
            self.err = Some(err);
        }
    }

    /// `s.Scan()`.
    pub fn scan(&mut self) -> bool {
        if self.done {
            return false;
        }
        self.scan_called = true;
        loop {
            if self.end > self.start || self.err.is_some() {
                let at_eof = self.err.is_some();
                let (advance, token) = split(self.split, &self.buf[self.start..self.end], at_eof);
                if advance > self.end - self.start {
                    self.set_err(errors::new(
                        "bufio.Scanner: SplitFunc returns advance count beyond input",
                    ));
                    return false;
                }
                let base = self.start;
                self.start += advance;
                if let Some((a, b)) = token {
                    self.token = if a == usize::MAX {
                        "\u{FFFD}".as_bytes().to_vec()
                    } else {
                        self.buf[base + a..base + b].to_vec()
                    };
                    if self.err.is_none() || advance > 0 {
                        self.empties = 0;
                    } else {
                        self.empties += 1;
                        if self.empties > MAX_CONSECUTIVE_EMPTY_READS {
                            panic!("bufio.Scan: too many empty tokens without progressing");
                        }
                    }
                    return true;
                }
                self.token.clear();
            }
            if self.err.is_some() {
                self.start = 0;
                self.end = 0;
                return false;
            }
            if self.start > 0 && (self.end == self.buf.len() || self.start > self.buf.len() / 2) {
                self.buf.copy_within(self.start..self.end, 0);
                self.end -= self.start;
                self.start = 0;
            }
            if self.end == self.buf.len() {
                if self.buf.len() >= self.max_token_size || self.buf.len() > (i64::MAX as usize) / 2
                {
                    self.set_err(err_too_long());
                    return false;
                }
                // The first buffer is the one `Buffer` gave, at its size.
                let new_size = if self.buf.is_empty() && self.initial > 0 {
                    self.initial
                } else if self.buf.is_empty() {
                    START_BUF_SIZE.min(self.max_token_size)
                } else {
                    (self.buf.len() * 2).min(self.max_token_size)
                };
                let mut new_buf = vec![0u8; new_size];
                new_buf[..self.end - self.start].copy_from_slice(&self.buf[self.start..self.end]);
                self.buf = new_buf;
                self.end -= self.start;
                self.start = 0;
            }
            let mut tries = 0;
            loop {
                let end = self.end;
                let (n, err) = self.r.read(&mut self.buf[end..]);
                if n > self.buf.len() - self.end {
                    self.set_err(errors::new("bufio.Scanner: Read returned impossible count"));
                    break;
                }
                self.end += n;
                if let Some(e) = err {
                    self.set_err(e);
                    break;
                }
                if n > 0 {
                    self.empties = 0;
                    break;
                }
                tries += 1;
                if tries > MAX_CONSECUTIVE_EMPTY_READS {
                    self.set_err(err_no_progress());
                    break;
                }
            }
        }
    }
}

/// `bufio.Reader`.
pub struct Reader<R: IoReader> {
    r: R,
    buf: Vec<u8>,
    rpos: usize,
    wpos: usize,
    err: Option<Error>,
}

/// `bufio.NewReader(r)`.
pub fn new_reader<R: IoReader>(r: R) -> Reader<R> {
    Reader::new(r)
}

impl<R: IoReader> Reader<R> {
    pub fn new(r: R) -> Reader<R> {
        Reader {
            r,
            buf: vec![0u8; DEFAULT_BUF_SIZE],
            rpos: 0,
            wpos: 0,
            err: None,
        }
    }

    /// Reads once more into the buffer.
    fn fill(&mut self) {
        if self.rpos > 0 {
            self.buf.copy_within(self.rpos..self.wpos, 0);
            self.wpos -= self.rpos;
            self.rpos = 0;
        }
        for _ in 0..MAX_CONSECUTIVE_EMPTY_READS {
            let wpos = self.wpos;
            let (n, err) = self.r.read(&mut self.buf[wpos..]);
            self.wpos += n;
            if let Some(e) = err {
                self.err = Some(e);
                return;
            }
            if n > 0 {
                return;
            }
        }
        self.err = Some(err_no_progress());
    }

    fn take_err(&mut self) -> Option<Error> {
        self.err.take()
    }

    /// `r.ReadString(delim)`: up to and including `delim`; at the end of
    /// the input what was read and the error (`io.EOF`), so Go's `(line,
    /// err)` pair is kept as it is.
    pub fn read_string(&mut self, delim: u8) -> (String, Option<Error>) {
        let mut out: Vec<u8> = Vec::new();
        loop {
            if let Some(i) = self.buf[self.rpos..self.wpos]
                .iter()
                .position(|&b| b == delim)
            {
                out.extend_from_slice(&self.buf[self.rpos..self.rpos + i + 1]);
                self.rpos += i + 1;
                return (String::from_utf8_lossy(&out).into_owned(), None);
            }
            if self.err.is_some() {
                out.extend_from_slice(&self.buf[self.rpos..self.wpos]);
                self.rpos = self.wpos;
                let err = self.take_err();
                return (String::from_utf8_lossy(&out).into_owned(), err);
            }
            if self.wpos - self.rpos == self.buf.len() {
                // A full buffer: keep it and read on.
                out.extend_from_slice(&self.buf[self.rpos..self.wpos]);
                self.rpos = self.wpos;
            }
            self.fill();
        }
    }

    /// `r.ReadRune()`: the rune, its size and the error.
    pub fn read_rune(&mut self) -> (i32, usize, Option<Error>) {
        while self.rpos + utf8::UTF_MAX > self.wpos
            && !utf8::full_rune(&self.buf[self.rpos..self.wpos])
            && self.err.is_none()
            && self.wpos - self.rpos < self.buf.len()
        {
            self.fill();
        }
        if self.rpos == self.wpos {
            return (0, 0, Some(self.take_err().unwrap_or_else(io::eof)));
        }
        let (r, size) = utf8::decode_rune(&self.buf[self.rpos..self.wpos]);
        self.rpos += size.max(1);
        (r, size.max(1), None)
    }

    // `r.UnreadRune()`: puts back the `size` bytes `read_rune` just gave.
    pub(crate) fn unread(&mut self, size: usize) {
        self.rpos -= size;
    }
}

impl<R: IoReader> IoReader for Reader<R> {
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<Error>) {
        if p.is_empty() {
            return (0, None);
        }
        if self.rpos == self.wpos {
            if let Some(e) = self.take_err() {
                return (0, Some(e));
            }
            self.fill();
            if self.rpos == self.wpos {
                return (0, Some(self.take_err().unwrap_or_else(io::eof)));
            }
        }
        let n = p.len().min(self.wpos - self.rpos);
        p[..n].copy_from_slice(&self.buf[self.rpos..self.rpos + n]);
        self.rpos += n;
        (n, None)
    }
}

/// `bufio.Writer`: holds up to 4096 bytes before writing them to `W`.
pub struct Writer<W: IoWriter> {
    w: W,
    buf: Vec<u8>,
    n: usize,
    err: Option<Error>,
}

/// `bufio.NewWriter(w)`.
pub fn new_writer<W: IoWriter>(w: W) -> Writer<W> {
    Writer::new(w)
}

impl<W: IoWriter> Writer<W> {
    pub fn new(w: W) -> Writer<W> {
        Writer {
            w,
            buf: vec![0u8; DEFAULT_BUF_SIZE],
            n: 0,
            err: None,
        }
    }

    /// `b.Available()`.
    pub fn available(&self) -> usize {
        self.buf.len() - self.n
    }

    /// `b.Buffered()`.
    pub fn buffered(&self) -> usize {
        self.n
    }

    /// `b.Flush()`.
    pub fn flush(&mut self) -> Result<(), Error> {
        if let Some(e) = &self.err {
            return Err(e.clone());
        }
        if self.n == 0 {
            return Ok(());
        }
        let (n, mut err) = self.w.write(&self.buf[..self.n]);
        if n < self.n && err.is_none() {
            err = Some(errors::sentinel("io.ErrShortWrite", "short write"));
        }
        if let Some(e) = err {
            if n > 0 && n < self.n {
                self.buf.copy_within(n..self.n, 0);
            }
            self.n -= n.min(self.n);
            self.err = Some(e.clone());
            return Err(e);
        }
        self.n = 0;
        Ok(())
    }

    /// `b.WriteByte(c)`.
    pub fn write_byte(&mut self, c: u8) -> Result<(), Error> {
        if let Some(e) = &self.err {
            return Err(e.clone());
        }
        if self.available() == 0 && self.flush().is_err() {
            return Err(self
                .err
                .clone()
                .unwrap_or_else(|| errors::new("short write")));
        }
        self.buf[self.n] = c;
        self.n += 1;
        Ok(())
    }

    /// `b.WriteRune(r)`.
    pub fn write_rune(&mut self, r: i32) -> (usize, Option<Error>) {
        let mut tmp = [0u8; 4];
        let n = utf8::encode_rune(&mut tmp, r);
        IoWriter::write(self, &tmp[..n])
    }

    /// `b.WriteString(s)`.
    pub fn write_string(&mut self, s: &str) -> (usize, Option<Error>) {
        IoWriter::write(self, s.as_bytes())
    }
}

impl<W: IoWriter> IoWriter for Writer<W> {
    /// `b.Write(p)`: Go's loop: a write larger than the free space goes
    /// straight to `W` when nothing is buffered, else fills and flushes.
    fn write(&mut self, p: &[u8]) -> (usize, Option<Error>) {
        let mut p = p;
        let mut nn = 0;
        while p.len() > self.available() && self.err.is_none() {
            let n;
            if self.n == 0 {
                let (wn, err) = self.w.write(p);
                n = wn;
                self.err = err;
            } else {
                n = self.available();
                let start = self.n;
                self.buf[start..start + n].copy_from_slice(&p[..n]);
                self.n += n;
                let _ = self.flush();
            }
            nn += n;
            p = &p[n..];
        }
        if let Some(e) = &self.err {
            return (nn, Some(e.clone()));
        }
        let start = self.n;
        self.buf[start..start + p.len()].copy_from_slice(p);
        self.n += p.len();
        nn += p.len();
        (nn, None)
    }
}
