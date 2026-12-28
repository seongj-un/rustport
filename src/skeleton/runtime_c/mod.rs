//! The C runtime every converted C crate gets as `src/c.rs`: what the
//! program sees of the C library, written to print and fail as glibc does
//! (`printf` formats, `strerror` text, `strtol` edge cases, the C locale's
//! `ctype`). Converted code calls these instead of `print!`, `std::fs` or
//! `std::process`. Every function that changes files has a name starting
//! with `rt_` (`rt_fopen_write`); only functions whose C code changes
//! files may call them.
//!
//! Strings are bytes (`&[u8]`, no NUL): C `char *` text is bytes, and the
//! tests compare bytes.
//!
//! C `char` is `u8` here, but on x86_64 C's `char` is signed: where the C
//! code widens a `char` to `int` (`int c = s[i]`, `c < 0`, a `char` in
//! arithmetic or as an `int` argument), write `b as i8 as i32`, so a byte
//! from 0x80 up is negative as in C. `getc`/`fgetc` return `unsigned char`
//! values (0 to 255) or `EOF`, as in C.
#![allow(dead_code)]

use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom, Write};
use std::rc::Rc;

// ------------------------------------------------------------------- main

/// `argv` as `main` gets it: the program name first, then every argument,
/// as bytes (no NUL). `argc` is its length.
pub fn args() -> Vec<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;
    std::env::args_os().map(OsStringExt::into_vec).collect()
}

// ------------------------------------------------------------------ errno

thread_local! {
    static ERRNO: RefCell<i32> = const { RefCell::new(0) };
}

/// `errno`.
pub fn errno() -> i32 {
    ERRNO.with(|e| *e.borrow())
}

/// `errno = value`.
pub fn set_errno(value: i32) {
    ERRNO.with(|e| *e.borrow_mut() = value);
}

/// `ENOENT`, `EACCES` and the other error numbers the samples use.
pub const ENOENT: i32 = 2;
pub const EIO: i32 = 5;
pub const EACCES: i32 = 13;
pub const EEXIST: i32 = 17;
pub const ENOTDIR: i32 = 20;
pub const EISDIR: i32 = 21;
pub const EINVAL: i32 = 22;
pub const ERANGE: i32 = 34;

/// `strerror(e)`: glibc's English text (`No such file or directory`,
/// `Unknown error 1000`).
pub fn strerror(e: i32) -> Vec<u8> {
    let text = std::io::Error::from_raw_os_error(e).to_string();
    let text = match text.rfind(" (os error ") {
        Some(at) => text[..at].to_string(),
        None => text,
    };
    text.into_bytes()
}

/// `perror(s)`: `s: <strerror(errno)>` on stderr (just the text when `s`
/// is empty).
pub fn perror(s: &[u8]) {
    let mut line = Vec::new();
    if !s.is_empty() {
        line.extend_from_slice(s);
        line.extend_from_slice(b": ");
    }
    line.extend_from_slice(&strerror(errno()));
    line.push(b'\n');
    stderr().write_bytes(&line, Put::Bytes);
}

fn errno_of(e: &std::io::Error) -> i32 {
    e.raw_os_error().unwrap_or(EIO)
}

// ---------------------------------------------------------------- streams

/// What a `FILE *` reads from or writes to.
enum Inner {
    Stdin,
    Stdout,
    Stderr,
    Reader(std::fs::File),
    Writer(std::fs::File),
    Closed,
}

impl Inner {
    /// Another handle on the open file, which shares its position.
    fn handle(&self) -> std::io::Result<std::fs::File> {
        use std::os::fd::AsFd;
        let fd = match self {
            Inner::Stdin => std::io::stdin().as_fd().try_clone_to_owned(),
            Inner::Stdout => std::io::stdout().as_fd().try_clone_to_owned(),
            Inner::Stderr => std::io::stderr().as_fd().try_clone_to_owned(),
            Inner::Reader(file) | Inner::Writer(file) => file.as_fd().try_clone_to_owned(),
            Inner::Closed => Err(std::io::Error::from_raw_os_error(9)), // EBADF
        };
        fd.map(std::fs::File::from)
    }
}

struct Stream {
    inner: Inner,
    /// Read side: bytes read ahead and not yet given out.
    ahead: Vec<u8>,
    at: usize,
    /// Read side: how many bytes of the input were given out (what was
    /// put back is not), or after a move where in the file the stream is:
    /// where glibc's 4096-byte blocks end ([`stdin::getline`]).
    given: usize,
    eof: bool,
    error: bool,
    /// Write side: bytes not yet written (stdout and files are fully
    /// buffered, as glibc buffers them when they are not a terminal).
    out: Vec<u8>,
    /// glibc has made the stream's buffer: at its first write. Before
    /// that, `fwrite` and `fputs` of 4096 bytes or more write at once, and
    /// again after `fseek`, moved or not.
    buffered: bool,
    /// Opened with `a`: whatever waits goes to the end of the file.
    append: bool,
}

/// How a call adds bytes to a fully buffered stream, as glibc 2.39 does
/// (`c_expected.c`'s `BUFFERING` table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Put {
    /// `putc`, `fputc`, `putchar`, `printf`, `fprintf`, the newline of
    /// `puts`: byte by byte. A full buffer is written out when the next
    /// byte comes, not when it fills: 4096 bytes may wait.
    Bytes,
    /// `fwrite`, `fputs` and the text of `puts` (glibc's `xsputn`): what
    /// fits goes in the buffer; if more is left, the buffer is written
    /// out, whole 4096-byte blocks of the rest are written at once and
    /// the remainder waits.
    Block,
}

/// A `FILE *`. Clones share the stream, as copies of a pointer do.
#[derive(Clone)]
pub struct File(Rc<RefCell<Stream>>);

impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FILE")
    }
}

impl PartialEq for File {
    fn eq(&self, other: &File) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The size of glibc's buffer for a fully buffered stream (a pipe or a
/// file): it is written out when full and more comes ([`Put`]).
const BUFFER: usize = 4096;

impl File {
    fn new(inner: Inner) -> File {
        File(Rc::new(RefCell::new(Stream {
            inner,
            ahead: Vec::new(),
            at: 0,
            given: 0,
            eof: false,
            error: false,
            out: Vec::new(),
            buffered: false,
            append: false,
        })))
    }

    /// Writes `bytes`: buffered for stdout and files, the way `put` says
    /// glibc does, so stdout and stderr text interleave as in the
    /// original; at once for stderr. Returns false on a write error.
    fn write_bytes(&self, bytes: &[u8], put: Put) -> bool {
        {
            let mut s = self.0.borrow_mut();
            match s.inner {
                Inner::Stderr => {
                    let mut err = std::io::stderr().lock();
                    return err.write_all(bytes).and_then(|_| err.flush()).is_ok();
                }
                Inner::Stdout | Inner::Writer(_) => {}
                _ => {
                    s.error = true;
                    set_errno(9); // EBADF: not open for writing
                    return false;
                }
            }
        }
        let mut ok = true;
        match put {
            Put::Bytes => {
                let mut rest = bytes;
                while !rest.is_empty() {
                    let full = {
                        let mut s = self.0.borrow_mut();
                        s.buffered = true;
                        s.out.len() >= BUFFER
                    };
                    if full {
                        ok &= self.write_out();
                    }
                    let mut s = self.0.borrow_mut();
                    let n = rest.len().min(BUFFER - s.out.len());
                    s.out.extend_from_slice(&rest[..n]);
                    rest = &rest[n..];
                }
            }
            Put::Block => {
                let rest = {
                    let mut s = self.0.borrow_mut();
                    let space = if s.buffered { BUFFER - s.out.len() } else { 0 };
                    let n = space.min(bytes.len());
                    s.out.extend_from_slice(&bytes[..n]);
                    &bytes[n..]
                };
                if !rest.is_empty() {
                    ok &= self.write_out();
                    self.0.borrow_mut().buffered = true;
                    let whole = rest.len() - rest.len() % BUFFER;
                    if whole > 0 {
                        ok &= self.emit(&rest[..whole]);
                    }
                    self.0.borrow_mut().out.extend_from_slice(&rest[whole..]);
                }
            }
        }
        ok
    }

    /// `fflush(f)`: writes out what waits. Returns false on an error.
    pub fn flush(&self) -> bool {
        self.write_out()
    }

    /// Writes out everything that waits.
    fn write_out(&self) -> bool {
        let out = std::mem::take(&mut self.0.borrow_mut().out);
        if out.is_empty() {
            return !self.0.borrow().error;
        }
        self.emit(&out)
    }

    /// Writes `out` to the file or stdout now.
    fn emit(&self, out: &[u8]) -> bool {
        let mut s = self.0.borrow_mut();
        let result = match &mut s.inner {
            Inner::Stdout => {
                let mut o = std::io::stdout().lock();
                o.write_all(out).and_then(|_| o.flush())
            }
            Inner::Writer(file) => file.write_all(out),
            _ => Ok(()),
        };
        match result {
            Ok(()) => true,
            Err(e) => {
                s.error = true;
                set_errno(errno_of(&e));
                false
            }
        }
    }

    /// Reads ahead until `want` bytes wait or the input ends.
    fn fill(&self, want: usize) {
        let mut s = self.0.borrow_mut();
        while s.ahead.len() - s.at < want && !s.eof && !s.error {
            let mut chunk = [0u8; 8192];
            let read = match &mut s.inner {
                Inner::Stdin => std::io::stdin().lock().read(&mut chunk),
                Inner::Reader(file) => file.read(&mut chunk),
                _ => {
                    s.error = true;
                    set_errno(9);
                    return;
                }
            };
            match read {
                Ok(0) => s.eof = true,
                Ok(n) => {
                    let at = s.at;
                    s.ahead.drain(..at);
                    s.at = 0;
                    s.ahead.extend_from_slice(&chunk[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    s.error = true;
                    set_errno(errno_of(&e));
                }
            }
        }
    }

    /// Takes up to `n` read-ahead bytes.
    fn take(&self, n: usize) -> Vec<u8> {
        let mut s = self.0.borrow_mut();
        let end = s.at.saturating_add(n).min(s.ahead.len());
        let taken = s.ahead[s.at..end].to_vec();
        s.at = end;
        s.given += taken.len();
        taken
    }

    /// Puts back the byte [`getc`] just gave.
    fn put_back(&self) {
        let mut s = self.0.borrow_mut();
        s.at -= 1;
        s.given -= 1;
    }

    /// `ungetc`: the next read gives `byte` first.
    fn unget(&self, byte: u8) {
        let mut s = self.0.borrow_mut();
        if s.at == 0 {
            // Room before what waits, as much again each time: a place made
            // for one byte would move all the others for every byte.
            let room = s.ahead.len().max(64);
            let mut ahead = vec![0; room];
            ahead.append(&mut s.ahead);
            s.ahead = ahead;
            s.at = room;
        }
        s.at -= 1;
        let at = s.at;
        s.ahead[at] = byte;
        s.given = s.given.saturating_sub(1);
        s.eof = false;
    }

    /// `fseek`: whether it moved. What waits is written out first; then the
    /// file moves, and what was read ahead or put back is dropped. Without a
    /// move the stream stays where it was, with what `ungetc` put back (which
    /// glibc drops even then; C says nothing of it).
    fn seek_to(&self, offset: i64, whence: i32) -> bool {
        if !(0..=2).contains(&whence) {
            set_errno(EINVAL);
            return false;
        }
        if !self.0.borrow().out.is_empty() && !self.write_out() {
            return false;
        }
        let mut s = self.0.borrow_mut();
        s.buffered = false;
        let unread = (s.ahead.len() - s.at) as i64;
        let moved = s.inner.handle().and_then(|mut file| {
            // A pipe fails here (`ESPIPE`), whatever the offset.
            let here = file.stream_position()? as i64;
            let from = match whence {
                0 => 0,
                1 => here - unread,
                _ => {
                    let about = file.metadata()?;
                    if !about.is_file() {
                        return file.seek(SeekFrom::End(offset));
                    }
                    about.len() as i64
                }
            };
            let to = u64::try_from(from.wrapping_add(offset))
                .map_err(|_| std::io::Error::from_raw_os_error(EINVAL))?;
            file.seek(SeekFrom::Start(to))
        });
        match moved {
            Ok(at) => {
                s.ahead.clear();
                s.at = 0;
                s.given = at as usize;
                s.eof = false;
                true
            }
            Err(e) => {
                set_errno(errno_of(&e));
                false
            }
        }
    }

    /// `ftell`: where the next byte is read or written.
    fn tell(&self) -> i64 {
        let s = self.0.borrow();
        let here = s.inner.handle().and_then(|mut file| {
            if s.append && !s.out.is_empty() {
                file.seek(SeekFrom::End(0))
            } else {
                file.stream_position()
            }
        });
        let unread = (s.ahead.len() - s.at) as i64;
        let waiting = s.out.len() as i64;
        let at = here.map(|at| (at as i64).wrapping_sub(unread).wrapping_add(waiting));
        match at {
            Ok(at) if at >= 0 => at,
            Ok(_) => {
                // More put back than was read, or past the last position.
                set_errno(EINVAL);
                -1
            }
            Err(e) => {
                set_errno(errno_of(&e));
                -1
            }
        }
    }

    /// The next byte, left unread. An end of the input found here is not
    /// one the program has met ([`feof`]).
    fn peek(&self) -> Option<u8> {
        let ended = self.0.borrow().eof;
        self.fill(1);
        let mut s = self.0.borrow_mut();
        s.eof = ended;
        s.ahead.get(s.at).copied()
    }

    /// The next bytes up to a newline (with it), the end of one of glibc's
    /// 4096-byte blocks or the end of the input: what `getline` copies at
    /// once. Empty at the end of the input or on an error.
    fn line_part(&self) -> Vec<u8> {
        let mut want = 1;
        loop {
            self.fill(want);
            let (waiting, end) = {
                let s = self.0.borrow();
                let left_in_block = BUFFER - s.given % BUFFER;
                let ahead = &s.ahead[s.at..];
                let block = &ahead[..left_in_block.min(ahead.len())];
                match block.iter().position(|&b| b == b'\n') {
                    Some(at) => (at + 1, true),
                    None => (block.len(), block.len() == left_in_block),
                }
            };
            if end || waiting < want {
                return self.take(waiting);
            }
            want = waiting + 1;
        }
    }
}

thread_local! {
    /// Files opened for writing and not closed: `exit` writes them out.
    /// Held strongly, as glibc keeps every `FILE` until `fclose`: a stream
    /// the program dropped without closing still gets its text at `exit`.
    static OPEN: RefCell<Vec<File>> = const { RefCell::new(Vec::new()) };
    static STDIN: File = File::new(Inner::Stdin);
    static STDOUT: File = File::new(Inner::Stdout);
    static STDERR: File = File::new(Inner::Stderr);
}

/// `stdin`.
pub fn stdin() -> File {
    STDIN.with(File::clone)
}

/// `stdout`: fully buffered (cases run with stdout not a terminal), written
/// out at `exit`, `fflush`, and in 4096-byte blocks as glibc does: a full
/// buffer waits for the next byte (`printf`), `fwrite`/`fputs` of a whole
/// block go at once.
pub fn stdout() -> File {
    STDOUT.with(File::clone)
}

/// `stderr`: unbuffered.
pub fn stderr() -> File {
    STDERR.with(File::clone)
}

/// `fopen(path, mode)` for reading: `r` or `rb`. NULL is `None`, with
/// `errno` set (`ENOENT`). A folder opens, as in glibc; reading it fails
/// with `EISDIR`. Modes that change files are [`rt_fopen_write`].
pub fn fopen(path: &[u8], mode: &[u8]) -> Option<File> {
    if mode != b"r" && mode != b"rb" {
        set_errno(EINVAL);
        return None;
    }
    match std::fs::File::open(path_of(path)) {
        Ok(file) => Some(File::new(Inner::Reader(file))),
        Err(e) => {
            set_errno(errno_of(&e));
            None
        }
    }
}

/// `fopen(path, mode)` for the modes that change the file: `w`/`wb`
/// (empties it first) and `a`/`ab` (adds to the end). (`rt_`: it changes
/// files.)
pub fn rt_fopen_write(path: &[u8], mode: &[u8]) -> Option<File> {
    let mut options = std::fs::OpenOptions::new();
    match mode {
        b"w" | b"wb" => options.write(true).create(true).truncate(true),
        b"a" | b"ab" => options.append(true).create(true),
        _ => {
            set_errno(EINVAL);
            return None;
        }
    };
    match options.open(path_of(path)) {
        Ok(mut file) => {
            let append = mode[0] == b'a';
            if append {
                // Where glibc starts: `ftell` gives the size.
                let _ = file.seek(SeekFrom::End(0));
            }
            let f = File::new(Inner::Writer(file));
            f.0.borrow_mut().append = append;
            OPEN.with(|open| open.borrow_mut().push(f.clone()));
            Some(f)
        }
        Err(e) => {
            set_errno(errno_of(&e));
            None
        }
    }
}

fn path_of(path: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::path::PathBuf::from(std::ffi::OsStr::from_bytes(path))
}

/// `fclose(f)`: writes out what waits. 0, or `EOF` (-1) on an error.
pub fn fclose(f: File) -> i32 {
    let ok = f.flush();
    f.0.borrow_mut().inner = Inner::Closed;
    OPEN.with(|open| open.borrow_mut().retain(|g| *g != f));
    if ok { 0 } else { EOF }
}

/// How many files opened for writing are not closed yet. Tests only: a
/// closed file must leave the list, or a program that opens and closes
/// many files keeps every one of them until it ends.
#[cfg(test)]
pub fn open_files() -> usize {
    OPEN.with(|open| open.borrow().len())
}

/// `fflush(NULL)`: writes out stdout and every file still open for
/// writing (what `exit` does before ending). 0, or `EOF` when one failed.
pub fn fflush_all() -> i32 {
    let open: Vec<File> = OPEN.with(|open| open.borrow().clone());
    let mut ok = true;
    for f in open.iter().chain([stdout()].iter()) {
        ok &= f.flush();
    }
    if ok { 0 } else { EOF }
}

/// `fflush(f)`: 0, or `EOF` on an error.
pub fn fflush(f: &File) -> i32 {
    if f.flush() { 0 } else { EOF }
}

/// `EOF`.
pub const EOF: i32 = -1;

/// `getc(f)` / `fgetc(f)`: the next byte, or `EOF`.
pub fn getc(f: &File) -> i32 {
    f.fill(1);
    match f.take(1).first() {
        Some(&b) => i32::from(b),
        None => EOF,
    }
}

/// `getchar()`.
pub fn getchar() -> i32 {
    getc(&stdin())
}

/// `fgets(buf, size, f)`: the next line with its `\n`, at most `size - 1`
/// bytes; `None` (NULL) at the end of the input or on an error before any
/// byte.
pub fn fgets(size: usize, f: &File) -> Option<Vec<u8>> {
    // glibc: size 0 reads nothing and gives NULL; size 1 gives "".
    if size == 0 {
        return None;
    }
    let max = size - 1;
    let mut line = Vec::new();
    while line.len() < max {
        let c = getc(f);
        if c == EOF {
            break;
        }
        line.push(c as u8);
        if c == i32::from(b'\n') {
            break;
        }
    }
    if line.is_empty() && max > 0 {
        None
    } else {
        Some(line)
    }
}

/// `fread(buf, 1, n, f)`: up to `n` bytes; fewer at the end of the input
/// or on an error (see [`feof`], [`ferror`]).
pub fn fread(n: usize, f: &File) -> Vec<u8> {
    f.fill(n);
    f.take(n)
}

/// `feof(f)`: whether a read reached the end.
pub fn feof(f: &File) -> bool {
    let s = f.0.borrow();
    s.eof && s.at >= s.ahead.len()
}

/// `ferror(f)`: whether a read or write failed.
pub fn ferror(f: &File) -> bool {
    f.0.borrow().error
}

// ----------------------------------------------------------------- output

/// A value passed to `printf` and friends: `Int` for every integer type
/// and `char` (the length modifier in the format decides how it is read,
/// as C does: `%d` reads an `int`, `%lu` an `unsigned long`), `Double` for
/// `float` and `double`, `Str` for `char *` (bytes, no NUL).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Arg<'a> {
    Int(i64),
    Double(f64),
    Str(&'a [u8]),
}

/// `printf(fmt, ...)`: the number of bytes written.
pub fn printf(fmt: &[u8], args: &[Arg]) -> i32 {
    print_formatted(&stdout(), fmt, args)
}

/// `fprintf(f, fmt, ...)`: the number of bytes written, or -1 on an error.
pub fn fprintf(f: &File, fmt: &[u8], args: &[Arg]) -> i32 {
    print_formatted(f, fmt, args)
}

/// `printf` with its output going to `f`. Tests only: stdout cannot be
/// read back in a test.
#[cfg(test)]
pub fn printf_to(f: &File, fmt: &[u8], args: &[Arg]) -> i32 {
    print_formatted(f, fmt, args)
}

/// `printf` / `fprintf`, byte by byte as `vfprintf` adds its output
/// ([`Put::Bytes`]), the way the samples' build runs them: `cc -O2` with
/// Ubuntu's gcc turns on `_FORTIFY_SOURCE`, and every `printf` and
/// `fprintf` becomes `__printf_chk` / `__fprintf_chk`, which the compiler
/// does not turn into `puts`, `fputs` or `fwrite` (issue #35, measured on
/// glibc 2.39 with gcc 13). Built without it (gcc -O0, clang,
/// `-U_FORTIFY_SOURCE`) `fprintf(f, "%s", s)` and `fprintf(f, "text")`
/// become `fputs` / `fwrite`, which write a full 4096-byte block at once
/// instead of when the next byte comes; only the moment a block is written
/// differs. `printf` writes the same blocks either way (the `puts` made of
/// `printf("%s\n", s)` ends with the next byte, its newline).
fn print_formatted(f: &File, fmt: &[u8], args: &[Arg]) -> i32 {
    let text = format(fmt, args);
    if f.write_bytes(&text, Put::Bytes) {
        text.len() as i32
    } else {
        -1
    }
}

/// `snprintf(buf, size, fmt, ...)`: writes at most `size - 1` bytes of
/// the text and a NUL into `buf` (`buf.len() >= size`), and returns the
/// length of the whole text.
pub fn snprintf(buf: &mut [u8], size: usize, fmt: &[u8], args: &[Arg]) -> i32 {
    let text = format(fmt, args);
    if size > 0 {
        let n = text.len().min(size - 1);
        buf[..n].copy_from_slice(&text[..n]);
        buf[n] = 0;
    }
    text.len() as i32
}

/// `sprintf` into a growing buffer: the formatted bytes.
pub fn format(fmt: &[u8], args: &[Arg]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut next = args.iter();
    let mut i = 0;
    while i < fmt.len() {
        let b = fmt[i];
        i += 1;
        if b != b'%' {
            out.push(b);
            continue;
        }
        let mut spec = Spec::default();
        while i < fmt.len() {
            match fmt[i] {
                b'-' => spec.left = true,
                b'+' => spec.plus = true,
                b' ' => spec.space = true,
                b'0' => spec.zero = true,
                b'#' => spec.alt = true,
                _ => break,
            }
            i += 1;
        }
        if i < fmt.len() && fmt[i] == b'*' {
            i += 1;
            let w = int_arg(next.next());
            if w < 0 {
                spec.left = true;
            }
            spec.width = w.unsigned_abs() as usize;
        } else {
            while i < fmt.len() && fmt[i].is_ascii_digit() {
                spec.width = spec.width * 10 + usize::from(fmt[i] - b'0');
                i += 1;
            }
        }
        if i < fmt.len() && fmt[i] == b'.' {
            i += 1;
            if i < fmt.len() && fmt[i] == b'*' {
                i += 1;
                let p = int_arg(next.next());
                spec.precision = (p >= 0).then_some(p as usize);
            } else {
                let mut p = 0;
                while i < fmt.len() && fmt[i].is_ascii_digit() {
                    p = p * 10 + usize::from(fmt[i] - b'0');
                    i += 1;
                }
                spec.precision = Some(p);
            }
        }
        let mut long = 0;
        let mut short = 0;
        while i < fmt.len() {
            match fmt[i] {
                b'l' | b'z' | b'j' | b't' | b'q' | b'L' => long += 1,
                b'h' => short += 1,
                _ => break,
            }
            i += 1;
        }
        let Some(&conv) = fmt.get(i) else {
            out.push(b'%');
            break;
        };
        i += 1;
        match conv {
            b'%' => out.push(b'%'),
            b'd' | b'i' => {
                let v = int_arg(next.next());
                let v = match (long, short) {
                    (0, 0) => i64::from(v as i32),
                    (0, 1) => i64::from(v as i16),
                    (0, _) => i64::from(v as i8),
                    _ => v,
                };
                let digits = v.unsigned_abs().to_string().into_bytes();
                spec.integer(&mut out, v < 0, &digits, b"");
            }
            b'u' | b'x' | b'X' | b'o' => {
                let v = int_arg(next.next());
                let v = match (long, short) {
                    (0, 0) => u64::from(v as u32),
                    (0, 1) => u64::from(v as u16),
                    (0, _) => u64::from(v as u8),
                    _ => v as u64,
                };
                let (digits, prefix): (Vec<u8>, &[u8]) = match conv {
                    b'x' => (
                        format!("{v:x}").into_bytes(),
                        if spec.alt && v != 0 { b"0x" } else { b"" },
                    ),
                    b'X' => (
                        format!("{v:X}").into_bytes(),
                        if spec.alt && v != 0 { b"0X" } else { b"" },
                    ),
                    b'o' => {
                        let mut d = format!("{v:o}").into_bytes();
                        if spec.alt && d[0] != b'0' {
                            d.insert(0, b'0');
                        }
                        (d, b"")
                    }
                    _ => (v.to_string().into_bytes(), b""),
                };
                spec.plus = false;
                spec.space = false;
                spec.integer(&mut out, false, &digits, prefix);
            }
            b'c' => {
                let v = int_arg(next.next()) as u8;
                spec.pad(&mut out, &[], &[v], false);
            }
            b's' => {
                let s = match next.next() {
                    Some(Arg::Str(s)) => c_str(s),
                    _ => b"(null)",
                };
                let s = match spec.precision {
                    Some(p) if p < s.len() => &s[..p],
                    _ => s,
                };
                spec.pad(&mut out, &[], s, false);
            }
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' => {
                let v = match next.next() {
                    Some(Arg::Double(x)) => *x,
                    Some(Arg::Int(n)) => *n as f64,
                    _ => 0.0,
                };
                spec.float(&mut out, v, conv);
            }
            other => {
                // Outside v1 (`%p`, `%n`, `%a`): printed as written.
                out.push(b'%');
                out.push(other);
            }
        }
    }
    out
}

fn int_arg(arg: Option<&Arg>) -> i64 {
    match arg {
        Some(Arg::Int(v)) => *v,
        Some(Arg::Double(x)) => *x as i64,
        _ => 0,
    }
}

#[derive(Default)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    zero: bool,
    alt: bool,
    width: usize,
    precision: Option<usize>,
}

impl Spec {
    /// `sign + prefix + body`, padded to the width: spaces on the left,
    /// spaces on the right (`-`), or zeros after the sign (`0`).
    fn pad(&self, out: &mut Vec<u8>, sign_and_prefix: &[u8], body: &[u8], zeros: bool) {
        let len = sign_and_prefix.len() + body.len();
        let fill = self.width.saturating_sub(len);
        if self.left {
            out.extend_from_slice(sign_and_prefix);
            out.extend_from_slice(body);
            out.extend(std::iter::repeat_n(b' ', fill));
        } else if zeros {
            out.extend_from_slice(sign_and_prefix);
            out.extend(std::iter::repeat_n(b'0', fill));
            out.extend_from_slice(body);
        } else {
            out.extend(std::iter::repeat_n(b' ', fill));
            out.extend_from_slice(sign_and_prefix);
            out.extend_from_slice(body);
        }
    }

    fn sign(&self, negative: bool) -> &'static [u8] {
        if negative {
            b"-"
        } else if self.plus {
            b"+"
        } else if self.space {
            b" "
        } else {
            b""
        }
    }

    fn integer(&self, out: &mut Vec<u8>, negative: bool, digits: &[u8], prefix: &[u8]) {
        let mut body = digits.to_vec();
        if let Some(p) = self.precision {
            if p == 0 && digits == b"0" {
                body.clear();
            }
            while body.len() < p {
                body.insert(0, b'0');
            }
        }
        let mut head = self.sign(negative).to_vec();
        head.extend_from_slice(prefix);
        self.pad(out, &head, &body, self.zero && self.precision.is_none());
    }

    fn float(&self, out: &mut Vec<u8>, v: f64, conv: u8) {
        let upper = conv.is_ascii_uppercase();
        let sign = self.sign(v.is_sign_negative());
        if !v.is_finite() {
            let text: &[u8] = match (v.is_nan(), upper) {
                (true, false) => b"nan",
                (true, true) => b"NAN",
                (false, false) => b"inf",
                (false, true) => b"INF",
            };
            self.pad(out, sign, text, false);
            return;
        }
        let p = self.precision.unwrap_or(6);
        let a = v.abs();
        let mut body = match conv.to_ascii_lowercase() {
            b'f' => format!("{a:.p$}").into_bytes(),
            b'e' => exp_form(a, p),
            _ => {
                let p = p.max(1);
                let e = exp10_after_rounding(a, p - 1);
                let mut text = if e < -4 || e >= p as i32 {
                    exp_form(a, p - 1)
                } else {
                    let f = (p as i32 - 1 - e) as usize;
                    format!("{a:.f$}").into_bytes()
                };
                if !self.alt {
                    trim_zeros(&mut text);
                }
                text
            }
        };
        // `#`: the point stays even with no digit after it (`%#.0f` of 3
        // is `3.`, `%#g` of 100000 is `100000.`).
        if self.alt && !body.contains(&b'.') {
            let at = body.iter().position(|&b| b == b'e').unwrap_or(body.len());
            body.insert(at, b'.');
        }
        if upper {
            body.make_ascii_uppercase();
        }
        self.pad(out, sign, &body, self.zero);
    }
}

/// `%e` digits: `1.234568e+04` (at least two exponent digits).
fn exp_form(a: f64, p: usize) -> Vec<u8> {
    let text = format!("{a:.p$e}");
    let (mantissa, exp) = text.split_once('e').unwrap_or((&text, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let sign = if exp < 0 { '-' } else { '+' };
    format!("{mantissa}e{sign}{:02}", exp.unsigned_abs()).into_bytes()
}

/// The decimal exponent of `a` once rounded to `p` digits after the
/// point in `%e` form (what `%g` chooses by).
fn exp10_after_rounding(a: f64, p: usize) -> i32 {
    if a == 0.0 {
        return 0;
    }
    let text = format!("{a:.p$e}");
    text.split_once('e')
        .and_then(|(_, e)| e.parse().ok())
        .unwrap_or(0)
}

/// `%g` without `#`: drops trailing zeros after the point, and the point.
fn trim_zeros(text: &mut Vec<u8>) {
    let exp_at = text.iter().position(|&b| b == b'e').unwrap_or(text.len());
    let (mantissa, exp) = text.split_at(exp_at);
    if !mantissa.contains(&b'.') {
        return;
    }
    let mut m = mantissa.to_vec();
    while m.last() == Some(&b'0') {
        m.pop();
    }
    if m.last() == Some(&b'.') {
        m.pop();
    }
    m.extend_from_slice(exp);
    *text = m;
}

/// The C string in `s`: the bytes before the first NUL (all of `s` when it
/// has none). A whole `snprintf` buffer passed as text ends at its NUL.
pub fn c_str(s: &[u8]) -> &[u8] {
    match s.iter().position(|&b| b == 0) {
        Some(at) => &s[..at],
        None => s,
    }
}

/// `puts(s)`: `s` (up to its NUL) and a newline on stdout; the number of
/// bytes written, as glibc returns it, or `EOF`.
pub fn puts(s: &[u8]) -> i32 {
    let s = c_str(s);
    let out = stdout();
    if out.write_bytes(s, Put::Block) && out.write_bytes(b"\n", Put::Bytes) {
        i32::try_from(s.len() + 1).unwrap_or(i32::MAX)
    } else {
        EOF
    }
}

/// `putchar(c)`.
pub fn putchar(c: i32) -> i32 {
    fputc(c, &stdout())
}

/// `fputc(c, f)` / `putc(c, f)`: the byte written, or `EOF`.
pub fn fputc(c: i32, f: &File) -> i32 {
    if f.write_bytes(&[c as u8], Put::Bytes) {
        i32::from(c as u8)
    } else {
        EOF
    }
}

/// `fputs(s, f)`: `s` up to its NUL; 1, or `EOF` on an error.
pub fn fputs(s: &[u8], f: &File) -> i32 {
    if f.write_bytes(c_str(s), Put::Block) {
        1
    } else {
        EOF
    }
}

/// `fwrite(s, 1, n, f)`: the number of bytes written.
pub fn fwrite(s: &[u8], f: &File) -> usize {
    if f.write_bytes(s, Put::Block) {
        s.len()
    } else {
        0
    }
}

/// `exit(code)`: writes out stdout and every file still open for
/// writing, as glibc does, then ends the process with `code & 0xff` as its
/// status. `main` returning is `exit` with its value.
pub fn exit(code: i32) -> ! {
    run_at_exit();
    fflush_all();
    std::process::exit(code)
}

thread_local! {
    /// What `atexit` was given and has not run.
    static AT_EXIT: RefCell<Vec<fn()>> = const { RefCell::new(Vec::new()) };
}

/// `atexit(f)`: `exit`, and `main` returning, call `f` before they write out
/// the open files, the function given last first. Always 0. `f` is a plain
/// function: `atexit(cleanup)` is `c::atexit(cleanup)`.
pub fn atexit(f: fn()) -> i32 {
    AT_EXIT.with(|all| all.borrow_mut().push(f));
    0
}

/// Calls what `atexit` was given, each function once. One of them may give
/// `atexit` another, which runs next, or call `exit`, which runs the rest.
fn run_at_exit() {
    while let Some(f) = AT_EXIT.with(|all| all.borrow_mut().pop()) {
        f();
    }
}

// ---------------------------------------------------------------- numbers

/// `isspace` in the C locale.
fn c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

/// The integer at the start of `s` as `strtol` and `strtoul` read it: its
/// `-`, its digits' value (`None` past 64 bits) and the bytes read. `None`
/// without a number, or with a base C does not have (`EINVAL`).
fn integer(s: &[u8], base: i32) -> Option<(bool, Option<u64>, usize)> {
    let mut i = 0;
    while i < s.len() && c_space(s[i]) {
        i += 1;
    }
    let negative = matches!(s.get(i), Some(b'-'));
    if matches!(s.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    let mut base = base as u32;
    let hex_prefix = matches!(s.get(i), Some(b'0')) && matches!(s.get(i + 1), Some(b'x' | b'X'));
    if (base == 0 || base == 16) && hex_prefix && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit) {
        base = 16;
        i += 2;
    } else if base == 0 {
        base = if matches!(s.get(i), Some(b'0')) {
            8
        } else {
            10
        };
    }
    if !(2..=36).contains(&base) {
        set_errno(EINVAL);
        return None;
    }
    let start = i;
    let mut value = Some(0u64);
    while let Some(d) = s.get(i).and_then(|c| (*c as char).to_digit(base)) {
        value = value
            .and_then(|v| v.checked_mul(u64::from(base)))
            .and_then(|v| v.checked_add(u64::from(d)));
        i += 1;
    }
    (i > start).then_some((negative, value, i))
}

/// `strtol(s, &end, base)`: the value and how many bytes it read (0 when
/// no number was read: `end == s`). Out of range gives `LONG_MAX` or
/// `LONG_MIN` with `errno = ERANGE`.
pub fn strtol(s: &[u8], base: i32) -> (i64, usize) {
    let Some((negative, value, read)) = integer(s, base) else {
        return (0, 0);
    };
    let limit = if negative {
        1u64 << 63
    } else {
        (1u64 << 63) - 1
    };
    let v = match value.filter(|v| *v <= limit) {
        Some(v) if negative => (v as i64).wrapping_neg(),
        Some(v) => v as i64,
        None => {
            set_errno(ERANGE);
            if negative { i64::MIN } else { i64::MAX }
        }
    };
    (v, read)
}

/// `strtoll(s, &end, base)` and `strtoimax`: [`strtol`], since `long long`
/// has the 64 bits of `long`.
pub fn strtoll(s: &[u8], base: i32) -> (i64, usize) {
    strtol(s, base)
}

/// `strtoul(s, &end, base)`, `strtoull` and `strtoumax`: as [`strtol`] for
/// `unsigned long`: a `-` negates the value (`-1` is `ULONG_MAX`), past 64
/// bits is `ULONG_MAX` with `errno = ERANGE`.
pub fn strtoul(s: &[u8], base: i32) -> (u64, usize) {
    match integer(s, base) {
        None => (0, 0),
        Some((negative, Some(v), read)) => (if negative { v.wrapping_neg() } else { v }, read),
        Some((_, None, read)) => {
            set_errno(ERANGE);
            (u64::MAX, read)
        }
    }
}

/// `atol(s)` and `atoll(s)`: `strtol(s, NULL, 10)`.
pub fn atol(s: &[u8]) -> i64 {
    strtol(s, 10).0
}

/// `atoi(s)`: `strtol(s, NULL, 10)` as an `int` (out of range is
/// undefined in C and outside v1).
pub fn atoi(s: &[u8]) -> i32 {
    let errno_before = errno();
    let (v, _) = strtol(s, 10);
    set_errno(errno_before);
    v as i32
}

/// `strtod(s, &end)`: the value and how many bytes it read. Decimal,
/// hexadecimal (`0x1p3`), `inf`/`infinity`/`nan` in any case; out of range
/// gives `HUGE_VAL` or 0 with `errno = ERANGE`.
pub fn strtod(s: &[u8]) -> (f64, usize) {
    let mut i = 0;
    while i < s.len() && c_space(s[i]) {
        i += 1;
    }
    let start = i;
    if matches!(s.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    let word = |w: &[u8], at: usize| {
        s.len() >= at + w.len() && s[at..at + w.len()].eq_ignore_ascii_case(w)
    };
    let negative = s.get(start) == Some(&b'-');
    if word(b"infinity", i) || word(b"inf", i) {
        let n = if word(b"infinity", i) { 8 } else { 3 };
        let v = if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
        return (v, i + n);
    }
    if word(b"nan", i) {
        let v = if negative { -f64::NAN } else { f64::NAN };
        // `nan(chars)`: letters, digits and `_` up to a `)` are read too.
        let mut j = i + 4;
        if s.get(i + 3) == Some(&b'(') {
            while s
                .get(j)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
            {
                j += 1;
            }
            if s.get(j) == Some(&b')') {
                return (v, j + 1);
            }
        }
        return (v, i + 3);
    }
    if s.get(i) == Some(&b'0') && matches!(s.get(i + 1), Some(b'x' | b'X')) {
        return strtod_hex(s, i, negative);
    }
    let digits_from = i;
    let mut seen = 0;
    while s.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
        seen += 1;
    }
    if s.get(i) == Some(&b'.') {
        let dot = i;
        i += 1;
        while s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
            seen += 1;
        }
        if seen == 0 {
            i = dot;
        }
    }
    if seen == 0 {
        return (0.0, 0);
    }
    if matches!(s.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(s.get(j), Some(b'-' | b'+')) {
            j += 1;
        }
        if s.get(j).is_some_and(u8::is_ascii_digit) {
            while s.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            i = j;
        }
    }
    let text = std::str::from_utf8(&s[digits_from..i]).unwrap_or("0");
    let mut v: f64 = text.parse().unwrap_or(0.0);
    if negative {
        v = -v;
    }
    // Too large (HUGE_VAL), or too small for a normal double: ERANGE.
    let mantissa = text.split(['e', 'E']).next().unwrap_or("");
    let nonzero = mantissa.bytes().any(|b| (b'1'..=b'9').contains(&b));
    if v.is_infinite() || (nonzero && v.abs() < f64::MIN_POSITIVE) {
        set_errno(ERANGE);
    }
    (v, i)
}

/// `atof(s)`: `strtod(s, NULL)`.
pub fn atof(s: &[u8]) -> f64 {
    strtod(s).0
}

/// `strtof(s, &end)`: as [`strtod`] for `float`, the decimal digits rounded
/// once. A hexadecimal number no `float` holds exactly stops the program.
pub fn strtof(s: &[u8]) -> (f32, usize) {
    let (wide, read) = strtod(s);
    let from = s[..read]
        .iter()
        .position(|&b| !c_space(b) && b != b'-' && b != b'+')
        .unwrap_or(read);
    let digits = &s[from..read];
    let hex = digits.len() > 1 && digits[1].eq_ignore_ascii_case(&b'x');
    if hex || !digits.iter().any(u8::is_ascii_digit) || wide.is_nan() {
        // `inf`, `nan`, nothing read, or hexadecimal digits.
        let v = wide as f32;
        if hex && f64::from(v) != wide {
            panic!("a hexadecimal number that a float cannot hold exactly (outside rustport v1)");
        }
        return (v, read);
    }
    let text = std::str::from_utf8(digits).unwrap_or("0");
    let v: f32 = text.parse().unwrap_or(0.0);
    let nonzero = text.split(['e', 'E']).next().unwrap_or("").bytes();
    let nonzero = nonzero.into_iter().any(|b| (b'1'..=b'9').contains(&b));
    if v.is_infinite() || (nonzero && v < f32::MIN_POSITIVE) {
        set_errno(ERANGE);
    }
    (if wide.is_sign_negative() { -v } else { v }, read)
}

/// One hexadecimal digit into `m * 2^exp`: the first 120 bits are kept
/// exactly, later digits only say whether anything nonzero follows.
fn hex_digit(d: u32, fraction: bool, m: &mut u128, exp: &mut i64, sticky: &mut bool) {
    if *m >> 116 == 0 {
        *m = *m << 4 | u128::from(d);
        if fraction {
            *exp -= 4;
        }
    } else {
        *sticky |= d != 0;
        if !fraction {
            *exp += 4;
        }
    }
}

/// `m * 2^exp` (plus something nonzero below it when `sticky`), `m > 0`,
/// rounded to the nearest double with ties to even, as glibc rounds; and
/// whether rounding changed the value.
fn round_binary(m: u128, exp: i64, sticky: bool) -> (f64, bool) {
    let bits = 128 - i64::from(m.leading_zeros());
    let top = exp + bits - 1;
    if top > 1023 {
        return (f64::INFINITY, true);
    }
    // The lowest bit kept: 52 below the top bit, never below 2^-1074.
    let mut lo = (top - 52).max(-1074);
    let shift = lo - exp;
    let (mut sig, inexact) = if shift <= 0 {
        // Exact (with `sticky` set, `m` has 117 bits or more and shift > 0).
        ((m << -shift) as u64, sticky)
    } else if shift > 128 {
        (0, true)
    } else {
        let kept = if shift == 128 { 0 } else { m >> shift };
        let rest = if shift == 128 {
            m
        } else {
            m & ((1u128 << shift) - 1)
        };
        let half = 1u128 << (shift - 1);
        let up = rest > half || (rest == half && (sticky || kept & 1 == 1));
        ((kept + u128::from(up)) as u64, rest != 0 || sticky)
    };
    if sig == 1 << 53 {
        sig >>= 1;
        lo += 1;
    }
    if sig == 0 {
        return (0.0, inexact);
    }
    if sig < 1 << 52 {
        // Subnormal: `lo` is -1074, the bits are the significand itself.
        return (f64::from_bits(sig), inexact);
    }
    let biased = lo + 52 + 1023;
    if biased >= 2047 {
        return (f64::INFINITY, true);
    }
    let bits = (biased as u64) << 52 | (sig & ((1 << 52) - 1));
    (f64::from_bits(bits), inexact)
}

/// `strtod` of a hexadecimal float (`0x1p3`, `0x.8`, `0x1Ap-2`) starting
/// at `i` (the `0`): hex digits with an optional point, then an optional
/// binary exponent. With no hex digit only the `0` is read. The digits are
/// rounded once, exactly, so subnormals and ties come out as glibc's.
fn strtod_hex(s: &[u8], i: usize, negative: bool) -> (f64, usize) {
    let hex = |at: usize| s.get(at).and_then(|c| (*c as char).to_digit(16));
    let mut j = i + 2;
    let (mut m, mut exp, mut sticky) = (0u128, 0i64, false);
    let mut digits = 0;
    while let Some(d) = hex(j) {
        hex_digit(d, false, &mut m, &mut exp, &mut sticky);
        digits += 1;
        j += 1;
    }
    if s.get(j) == Some(&b'.') {
        let mut k = j + 1;
        while let Some(d) = hex(k) {
            hex_digit(d, true, &mut m, &mut exp, &mut sticky);
            digits += 1;
            k += 1;
        }
        if digits > 0 {
            j = k;
        }
    }
    if digits == 0 {
        return (if negative { -0.0 } else { 0.0 }, i + 1);
    }
    if matches!(s.get(j), Some(b'p' | b'P')) {
        let mut k = j + 1;
        let minus = s.get(k) == Some(&b'-');
        if matches!(s.get(k), Some(b'-' | b'+')) {
            k += 1;
        }
        if s.get(k).is_some_and(u8::is_ascii_digit) {
            let mut e: i64 = 0;
            while let Some(d) = s.get(k).filter(|c| c.is_ascii_digit()) {
                // Far past any double either way; more digits change nothing.
                e = (e * 10 + i64::from(d - b'0')).min(1 << 40);
                k += 1;
            }
            exp += if minus { -e } else { e };
            j = k;
        }
    }
    let (mut v, inexact) = if m == 0 {
        (0.0, false)
    } else {
        round_binary(m, exp, sticky)
    };
    // glibc: ERANGE on overflow, and on a result that is zero or
    // subnormal and not exact (`0x1p-1074` is exact: no ERANGE).
    if v.is_infinite() || (inexact && v.abs() < f64::MIN_POSITIVE) {
        set_errno(ERANGE);
    }
    if negative {
        v = -v;
    }
    (v, j)
}

// ------------------------------------------------------------------ scanf

/// Where `scanf`, `fscanf` and `sscanf` store a value: the variant of the C
/// variable's type (`int` and `%n` I32, `unsigned` U32, `long` I64, `size_t`
/// Usize, `short` I16, one `char` of `%c` U8, `float` F32, `double` F64).
/// `%s`, `%[...]` and `%5c` into a `char` array: `Str(&mut buf)` for a
/// `[u8; N]` the crate keeps (`%s` and `%[` end it with a NUL: read it with
/// `c_str(&buf)`), or `Text(&mut name, N)` for a `Vec<u8>` that gets the
/// text without the NUL, `N` being the size of the C array (32 for `char
/// name[32]`). A value too long for the array is undefined in C and stops
/// the program. For two elements of one array in one call, read into two
/// locals that start with the elements' values, then store both.
#[derive(Debug)]
pub enum In<'a> {
    I8(&'a mut i8),
    U8(&'a mut u8),
    I16(&'a mut i16),
    U16(&'a mut u16),
    I32(&'a mut i32),
    U32(&'a mut u32),
    I64(&'a mut i64),
    U64(&'a mut u64),
    Isize(&'a mut isize),
    Usize(&'a mut usize),
    F32(&'a mut f32),
    F64(&'a mut f64),
    Str(&'a mut [u8]),
    Text(&'a mut Vec<u8>, usize),
}

const SCANF_LONG: &str = "scanf: a value longer than its array (outside rustport v1)";
const SCANF_TYPE: &str =
    "scanf: a conversion into a variable of another type (outside rustport v1)";

impl In<'_> {
    /// Stores the low `bits` bits of `v`, as C does through the pointer.
    fn set_integer(&mut self, v: u64, bits: u32) {
        match (self, bits) {
            (In::I8(p), 8) => **p = v as i8,
            (In::U8(p), 8) => **p = v as u8,
            (In::I16(p), 16) => **p = v as i16,
            (In::U16(p), 16) => **p = v as u16,
            (In::I32(p), 32) => **p = v as i32,
            (In::U32(p), 32) => **p = v as u32,
            (In::I64(p), 64) => **p = v as i64,
            (In::U64(p), 64) => **p = v,
            (In::Isize(p), 64) => **p = v as isize,
            (In::Usize(p), 64) => **p = v as usize,
            _ => panic!("{SCANF_TYPE}"),
        }
    }

    /// Stores the byte number `at` of a text.
    fn set_byte(&mut self, at: usize, b: u8) {
        match self {
            In::Str(buf) => match buf.get_mut(at) {
                Some(place) => *place = b,
                None => panic!("{SCANF_LONG}"),
            },
            In::Text(text, size) => {
                if at >= *size {
                    panic!("{SCANF_LONG}");
                }
                text.truncate(at);
                text.push(b);
            }
            In::U8(p) if at == 0 => **p = b,
            In::I8(p) if at == 0 => **p = b as i8,
            In::U8(_) | In::I8(_) => panic!("{SCANF_LONG}"),
            _ => panic!("{SCANF_TYPE}"),
        }
    }

    /// Ends a text of `len` bytes with its NUL (a `Text` only needs the
    /// room for it).
    fn end_text(&mut self, len: usize) {
        self.set_byte(len, 0);
        if let In::Text(text, _) = self {
            text.pop();
        }
    }
}

/// What a scan reads: `c` is the last byte it took, or `EOF`, after which
/// it takes nothing more; `read` counts the bytes (`%n`); `end_errno` is
/// `errno` as it was when the input ended, which glibc puts back whenever
/// it asks for more.
struct Input<'a> {
    next: &'a mut dyn FnMut() -> i32,
    back: &'a mut dyn FnMut(),
    peek: &'a mut dyn FnMut() -> Option<u8>,
    c: i32,
    read: usize,
    end_errno: i32,
}

impl Input<'_> {
    fn step(&mut self) -> i32 {
        if self.c == EOF {
            set_errno(self.end_errno);
            return EOF;
        }
        self.c = (self.next)();
        if self.c == EOF {
            self.end_errno = errno();
        } else {
            self.read += 1;
        }
        self.c
    }

    /// Takes the white space before a conversion. glibc keeps `errno` over
    /// it, with 0 as the `errno` of an end of the input met there.
    fn skip_space(&mut self) {
        let kept = errno();
        set_errno(0);
        while isspace(self.step()) {}
        set_errno(kept);
        self.unstep();
    }

    /// Puts the last byte back: the next read of the stream gives it again.
    fn unstep(&mut self) {
        if self.c != EOF {
            self.read -= 1;
            (self.back)();
        }
    }
}

/// Why a scan ends before its format does.
enum Ended {
    /// The input ended where a conversion or a text needed a byte.
    Input,
    /// A byte did not match; it stays unread.
    Mismatch,
}

/// The rest of a field width: `None` without one.
type Width = Option<usize>;

fn used(width: Width) -> Width {
    width.map(|w| w.saturating_sub(1))
}

/// `sscanf(s, fmt, ...)`: how many values it stored, or `EOF` (-1) when `s`
/// ends before the first one. The C format unchanged, and one [`In`] for
/// each conversion that stores (`%*d` does not): `sscanf(line, "p%d=%d",
/// &key, &value)` is `c::sscanf(line, b"p%d=%d", &mut [c::In::I32(&mut key),
/// c::In::I32(&mut value)])`. A variable the input does not reach keeps its
/// value, so start it with one (`let mut key = 0;`).
pub fn sscanf(s: &[u8], fmt: &[u8], places: &mut [In]) -> i32 {
    let s = c_str(s);
    let at = std::cell::Cell::new(0);
    let mut next = || match s.get(at.get()) {
        Some(&b) => {
            at.set(at.get() + 1);
            i32::from(b)
        }
        None => EOF,
    };
    let mut back = || at.set(at.get() - 1);
    let mut peek = || s.get(at.get()).copied();
    scan(&mut next, &mut back, &mut peek, fmt, places)
}

/// `vfscanf`: runs the format over the input.
fn scan(
    next: &mut dyn FnMut() -> i32,
    back: &mut dyn FnMut(),
    peek: &mut dyn FnMut() -> Option<u8>,
    fmt: &[u8],
    places: &mut [In],
) -> i32 {
    let mut input = Input {
        next,
        back,
        peek,
        c: 0,
        read: 0,
        end_errno: 0,
    };
    let mut done = 0;
    match directives(&mut input, c_str(fmt), places, &mut done) {
        Err(Ended::Input) if done == 0 => EOF,
        _ => done,
    }
}

fn directives(
    input: &mut Input,
    fmt: &[u8],
    places: &mut [In],
    done: &mut i32,
) -> Result<(), Ended> {
    let mut places = places.iter_mut();
    let mut skip_space = false;
    let mut i = 0;
    while i < fmt.len() {
        let b = fmt[i];
        i += 1;
        if c_space(b) {
            skip_space = true;
            continue;
        }
        if b != b'%' {
            if !b.is_ascii() {
                panic!("scanf: a format with a character outside ASCII (outside rustport v1)");
            }
            input.step();
            while skip_space && isspace(input.c) {
                input.step();
            }
            if input.c == EOF {
                return Err(Ended::Input);
            }
            skip_space = false;
            if input.c != i32::from(b) {
                input.unstep();
                return Err(Ended::Mismatch);
            }
            continue;
        }
        let store = fmt.get(i) != Some(&b'*');
        if !store {
            i += 1;
        }
        let mut width = 0usize;
        while let Some(d) = fmt.get(i).filter(|d| d.is_ascii_digit()) {
            width = width
                .saturating_mul(10)
                .saturating_add(usize::from(d - b'0'));
            i += 1;
        }
        let width: Width = (width > 0).then_some(width);
        let length = i;
        while matches!(fmt.get(i), Some(b'h' | b'l' | b'z' | b'j' | b't')) {
            i += 1;
        }
        let bits = match &fmt[length..i] {
            b"" => 32,
            b"h" => 16,
            b"hh" => 8,
            _ => 64,
        };
        let Some(&conv) = fmt.get(i) else {
            return Err(Ended::Mismatch);
        };
        i += 1;
        if skip_space || !matches!(conv, b'[' | b'c' | b'n') {
            input.skip_space();
            skip_space = false;
        }
        let mut place = || match places.next() {
            Some(place) => place,
            None => panic!("scanf: fewer variables than conversions (outside rustport v1)"),
        };
        match conv {
            b'%' => {
                if input.step() == EOF {
                    return Err(Ended::Input);
                }
                if input.c != i32::from(b'%') {
                    input.unstep();
                    return Err(Ended::Mismatch);
                }
            }
            b'n' => {
                if store {
                    place().set_integer(input.read as u64, bits);
                }
            }
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' => {
                let v = scan_integer(input, width, conv)?;
                if store {
                    place().set_integer(v, bits);
                    *done += 1;
                }
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A'
                if matches!(&fmt[length..i - 1], b"" | b"l") =>
            {
                let text = scan_float(input, width)?;
                let mut slot = if store { Some(place()) } else { None };
                let read = if bits == 32 {
                    let (v, read) = strtof(&text);
                    match &mut slot {
                        Some(In::F32(p)) if read > 0 => **p = v,
                        Some(In::F32(_)) | None => {}
                        _ => panic!("{SCANF_TYPE}"),
                    }
                    read
                } else {
                    let (v, read) = strtod(&text);
                    match &mut slot {
                        Some(In::F64(p)) if read > 0 => **p = v,
                        Some(In::F64(_)) | None => {}
                        _ => panic!("{SCANF_TYPE}"),
                    }
                    read
                };
                if read == 0 {
                    return Err(Ended::Mismatch);
                }
                *done += i32::from(store);
            }
            b'c' | b's' | b'[' if bits == 32 => {
                let mut set = [false; 256];
                match conv {
                    b'[' => i = scan_set(fmt, i, &mut set)?,
                    b's' => (0..=255).for_each(|b| set[usize::from(b)] = !c_space(b)),
                    _ => set = [true; 256],
                }
                let mut left = if conv == b'c' {
                    width.or(Some(1))
                } else {
                    width
                };
                let mut slot = if store { Some(place()) } else { None };
                if input.step() == EOF {
                    return Err(Ended::Input);
                }
                let mut len = 0;
                while input.c != EOF {
                    if !set[input.c as usize] {
                        input.unstep();
                        break;
                    }
                    if let Some(place) = &mut slot {
                        place.set_byte(len, input.c as u8);
                    }
                    len += 1;
                    left = used(left);
                    if left == Some(0) {
                        break;
                    }
                    input.step();
                }
                if len == 0 {
                    return Err(Ended::Mismatch);
                }
                if let Some(place) = &mut slot {
                    if conv != b'c' {
                        place.end_text(len);
                    }
                    *done += 1;
                }
            }
            _ => panic!(
                "scanf: the conversion %{} (outside rustport v1)",
                String::from_utf8_lossy(&fmt[length..i])
            ),
        }
    }
    // White space at the end of the format takes the input's.
    if skip_space {
        while isspace(input.step()) {}
        input.unstep();
    }
    Ok(())
}

/// The bytes a `%[...]` takes, and where the format goes on after its `]`.
fn scan_set(fmt: &[u8], from: usize, set: &mut [bool; 256]) -> Result<usize, Ended> {
    let mut i = from;
    let negate = fmt.get(i) == Some(&b'^');
    if negate {
        i += 1;
    }
    // A first `]` or `-` is one of the bytes.
    if let Some(&b) = fmt.get(i).filter(|b| matches!(b, b']' | b'-')) {
        set[usize::from(b)] = true;
        i += 1;
    }
    loop {
        let Some(&b) = fmt.get(i) else {
            return Err(Ended::Mismatch);
        };
        i += 1;
        if b == b']' {
            break;
        }
        let to = fmt.get(i).copied().filter(|to| *to != b']');
        match to {
            // `a-f`: up to the byte before `f`, which comes next itself.
            Some(to) if b == b'-' && fmt[i - 2] <= to => {
                set[usize::from(fmt[i - 2])..usize::from(to)]
                    .iter_mut()
                    .for_each(|taken| *taken = true);
            }
            _ => set[usize::from(b)] = true,
        }
    }
    if negate {
        set.iter_mut().for_each(|taken| *taken = !*taken);
    }
    Ok(i)
}

/// An integer conversion: takes the longest text that can start one, then
/// converts it as `strtol` or `strtoul` does. `%d` of a number past `long`
/// is `LONG_MAX` or `LONG_MIN`, cut to the variable's width by the caller,
/// as glibc does.
fn scan_integer(input: &mut Input, width: Width, conv: u8) -> Result<u64, Ended> {
    let mut width = width;
    let mut base = match conv {
        b'x' | b'X' => 16,
        b'o' => 8,
        b'i' => 0,
        _ => 10,
    };
    let mut text = Vec::new();
    if input.step() == EOF {
        return Err(Ended::Input);
    }
    if input.c == i32::from(b'-') || input.c == i32::from(b'+') {
        text.push(input.c as u8);
        width = used(width);
        input.step();
    }
    if width != Some(0) && input.c == i32::from(b'0') {
        width = used(width);
        text.push(b'0');
        input.step();
        let mark = tolower(input.c);
        if width != Some(0) && mark == i32::from(b'x') && (base == 0 || base == 16) {
            // The `x` is taken even when no digit follows.
            base = 16;
            width = used(width);
            input.step();
        } else if base == 0 {
            if width != Some(0) && mark == i32::from(b'b') {
                panic!(
                    "scanf: %i of a number starting with 0b, which glibc reads by the C standard of the build (outside rustport v1)"
                );
            }
            base = 8;
        }
    }
    if base == 0 {
        base = 10;
    }
    while input.c != EOF && width != Some(0) {
        let digit = (input.c as u8 as char).to_digit(base);
        if digit.is_none() {
            break;
        }
        text.push(input.c as u8);
        width = used(width);
        input.step();
    }
    input.unstep();
    if text.is_empty() || text == b"-" || text == b"+" {
        return Err(Ended::Mismatch);
    }
    Ok(if matches!(conv, b'd' | b'i') {
        strtol(&text, base as i32).0 as u64
    } else {
        strtoul(&text, base as i32).0
    })
}

/// A floating conversion: the text glibc takes for one, which `strtod` or
/// `strtof` then reads. It takes a byte at a time and puts back one at
/// most, so `1e` before a space takes the `e` too.
fn scan_float(input: &mut Input, width: Width) -> Result<Vec<u8>, Ended> {
    let mut width = used(width);
    let mut text = Vec::new();
    if input.step() == EOF {
        return Err(Ended::Input);
    }
    let sign = input.c == i32::from(b'-') || input.c == i32::from(b'+');
    if sign {
        text.push(input.c as u8);
        if width == Some(0) || input.step() == EOF {
            return Err(Ended::Mismatch);
        }
        width = used(width);
    }
    let word: &[u8] = match tolower(input.c) {
        c if c == i32::from(b'n') => b"nan",
        c if c == i32::from(b'i') => b"infinity",
        _ => b"",
    };
    if !word.is_empty() {
        text.push(input.c as u8);
        for (k, want) in word.iter().enumerate().skip(1) {
            // `inf` is a whole word; `infi` must go on to `infinity`.
            let whole = k == 3;
            if width == Some(0) || input.step() == EOF {
                if whole {
                    break;
                }
                return Err(Ended::Mismatch);
            }
            if tolower(input.c) != i32::from(*want) {
                if whole {
                    input.unstep();
                    break;
                }
                return Err(Ended::Mismatch);
            }
            width = used(width);
            text.push(input.c as u8);
        }
        if word == b"nan" && width != Some(0) && (input.peek)() == Some(b'(') {
            panic!("scanf: nan(...), which glibc reads by its version (outside rustport v1)");
        }
        return Ok(text);
    }
    let (mut digit, mut point, mut exponent, mut hex) = (false, false, false, false);
    if width != Some(0) && input.c == i32::from(b'0') {
        text.push(b'0');
        input.step();
        width = used(width);
        if width != Some(0) && tolower(input.c) == i32::from(b'x') {
            text.push(input.c as u8);
            hex = true;
            input.step();
            width = used(width);
        } else {
            digit = true;
        }
    }
    let exp_char = if hex { b'p' } else { b'e' };
    loop {
        let c = input.c;
        let after_exp = exponent && text.last() == Some(&exp_char);
        if isdigit(c) || (hex && !exponent && isxdigit(c)) {
            text.push(c as u8);
            digit = true;
        } else if after_exp && (c == i32::from(b'-') || c == i32::from(b'+')) {
            text.push(c as u8);
        } else if digit && !exponent && tolower(c) == i32::from(exp_char) {
            text.push(exp_char);
            exponent = true;
            point = true;
        } else if !point && c == i32::from(b'.') {
            text.push(b'.');
            point = true;
        } else {
            input.unstep();
            break;
        }
        if width == Some(0) || input.step() == EOF {
            break;
        }
        width = used(width);
    }
    let signs = usize::from(sign);
    if text.len() == signs || (hex && text.len() == 2 + signs) {
        return Err(Ended::Mismatch);
    }
    Ok(text)
}

// ----------------------------------------------------------------- random

/// `RAND_MAX`.
pub const RAND_MAX: i32 = 2_147_483_647;

/// glibc's additive generator: each number is the sum of the ones 3 and 31
/// before it.
struct Random {
    last: [u32; 31],
    at: usize,
}

impl Random {
    fn new(seed: u32) -> Random {
        let mut last = [0u32; 31];
        let mut word = i64::from(if seed == 0 { 1 } else { seed as i32 });
        for place in &mut last {
            *place = word as u32;
            word = 16807 * (word % 127_773) - 2836 * (word / 127_773);
            if word < 0 {
                word += 2_147_483_647;
            }
        }
        let mut random = Random { last, at: 3 };
        for _ in 0..310 {
            random.number();
        }
        random
    }

    fn number(&mut self) -> i32 {
        let sum = self.last[(self.at + 28) % 31].wrapping_add(self.last[self.at]);
        self.last[self.at] = sum;
        self.at = (self.at + 1) % 31;
        (sum >> 1) as i32
    }
}

thread_local! {
    static RANDOM: RefCell<Random> = RefCell::new(Random::new(1));
}

/// `srand(seed)`: `rand` then gives the numbers glibc gives for this seed.
pub fn srand(seed: u32) {
    RANDOM.with(|r| *r.borrow_mut() = Random::new(seed));
}

/// `rand()`: glibc's next number, 0 to [`RAND_MAX`]; without [`srand`], those
/// of `srand(1)`. Several `rand()` in the arguments of one C call
/// (`printf("%d %d", rand(), rand())`): gcc on x86-64 computes the last
/// argument first, gcc on AArch64 and clang the first one, as Rust does. Take
/// the values into locals before the call, in the order of gcc on x86-64
/// unless the cases' output shows the other.
pub fn rand() -> i32 {
    RANDOM.with(|r| r.borrow_mut().number())
}

// ------------------------------------------------------------------ ctype

/// `isalpha(c)` and the other `ctype` tests in the C locale: ASCII only;
/// bytes 128..=255 and `EOF` are none of them.
pub fn isalpha(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_alphabetic())
}
pub fn isdigit(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_digit())
}
pub fn isspace(c: i32) -> bool {
    u8::try_from(c).is_ok_and(c_space)
}
pub fn isupper(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_uppercase())
}
pub fn islower(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_lowercase())
}
pub fn isalnum(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_alphanumeric())
}
pub fn ispunct(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_punctuation())
}
pub fn isprint(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| (0x20..0x7f).contains(&b))
}
pub fn iscntrl(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b < 0x20 || b == 0x7f)
}
pub fn isxdigit(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_hexdigit())
}
pub fn isblank(c: i32) -> bool {
    c == i32::from(b' ') || c == i32::from(b'\t')
}
pub fn isgraph(c: i32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_graphic())
}
/// `toupper(c)`: ASCII letters only; anything else unchanged.
pub fn toupper(c: i32) -> i32 {
    match u8::try_from(c) {
        Ok(b) => i32::from(b.to_ascii_uppercase()),
        Err(_) => c,
    }
}
/// `tolower(c)`.
pub fn tolower(c: i32) -> i32 {
    match u8::try_from(c) {
        Ok(b) => i32::from(b.to_ascii_lowercase()),
        Err(_) => c,
    }
}

// ---------------------------------------------------------------- bsearch

/// `bsearch(key, base, n, size, compare)`: the index in `base` of the
/// element C finds, or `None` for `NULL`. When several elements equal the
/// key, or `base` is not sorted, C finds one element and `binary_search_by`
/// another or none, so do not use `binary_search_by` for it. `compare` takes
/// an element and gives what the C function gives for the key and that
/// element, in this order (an `Ordering` goes `as i32`): `bsearch(&k, t, n,
/// sizeof *t, by_id)` is `c::bsearch_by(&t[..n], |e| by_id(&k, e))`.
pub fn bsearch_by<T>(base: &[T], compare: impl FnMut(&T) -> i32) -> Option<usize> {
    let mut compare = compare;
    // The loop of glibc's `bits/stdlib-bsearch.h`.
    let (mut low, mut high) = (0, base.len());
    while low < high {
        let at = low + (high - low) / 2;
        match compare(&base[at]) {
            0 => return Some(at),
            c if c < 0 => high = at,
            _ => low = at + 1,
        }
    }
    None
}

// ------------------------------- scanf, getline and the position of a FILE

// `fseek`, `ftell`, `rewind` and `ungetc` move in the same buffer (issue
// #318). Not said below: prompts have those lines, and stay as they were.
/// `scanf`, `fscanf` and `getline`: they take their bytes from the same
/// buffer as `fgets`, `getc` and `fread` of that `File`.
pub mod stdin {
    use super::{EOF, File, In};

    /// The start of the file, for [`fseek`].
    pub const SEEK_SET: i32 = 0;

    /// Where the stream is, for [`fseek`].
    pub const SEEK_CUR: i32 = 1;

    /// The end of the file, for [`fseek`].
    pub const SEEK_END: i32 = 2;

    /// `fseek(f, offset, whence)`, `fseeko`: 0, or -1 with `errno` set (a
    /// position before the start of the file, a pipe), and then the stream
    /// stays where it was. Past the end is no error. A move clears what
    /// `feof` says and drops what `ungetc` put back. `fseek(f, 0, SEEK_END)`
    /// is `c::stdin::fseek(&f, 0, c::stdin::SEEK_END)`.
    pub fn fseek(f: &File, offset: i64, whence: i32) -> i32 {
        if f.seek_to(offset, whence) { 0 } else { EOF }
    }

    /// `ftell(f)`, `ftello`: where the stream is, in bytes from the start of
    /// the file, or -1 with `errno` set (a pipe).
    pub fn ftell(f: &File) -> i64 {
        f.tell()
    }

    /// `rewind(f)`: back to the start; clears what `feof` and `ferror` say.
    pub fn rewind(f: &File) {
        f.seek_to(0, SEEK_SET);
        let mut s = f.0.borrow_mut();
        s.eof = false;
        s.error = false;
    }

    /// `ungetc(byte, f)`: the next read of `f` gives `byte` first; the file
    /// does not change. Gives `byte` as an `unsigned char`, or `EOF` for
    /// `EOF`, which changes nothing. Clears what `feof` says.
    pub fn ungetc(byte: i32, f: &File) -> i32 {
        if byte == EOF {
            return EOF;
        }
        f.unget(byte as u8);
        i32::from(byte as u8)
    }

    /// `scanf(fmt, ...)`: how many values it stored, or `EOF` (-1) when the
    /// input ends before the first one. The C format unchanged, and one
    /// `c::In` for each conversion that stores (`%*d` does not):
    /// `scanf("%d", &n)` is `c::stdin::scanf(b"%d", &mut [c::In::I32(&mut
    /// n)])`. The byte that does not match stays unread, as in C. A variable
    /// the input does not reach keeps its value, so start it with one (`let
    /// mut n = 0;`).
    /// Reads in the arguments of one C call (`getchar()`, this function):
    /// gcc on x86-64 does the last argument first, gcc on AArch64 and clang
    /// the first one, as Rust does. Do them before the call, into locals, in
    /// the order of gcc on x86-64 unless the cases' output shows the other.
    pub fn scanf(fmt: &[u8], places: &mut [In]) -> i32 {
        fscanf(&super::stdin(), fmt, places)
    }

    /// `fscanf(f, fmt, ...)`: how many values it stored, or `EOF` (-1) when
    /// the input ends before the first one. The C format unchanged, and one
    /// `c::In` for each conversion that stores (`%*d` does not):
    /// `fscanf(f, "%d", &n)` is `c::stdin::fscanf(&f, b"%d", &mut
    /// [c::In::I32(&mut n)])`. The byte that does not match stays unread, as
    /// in C. A variable the input does not reach keeps its value, so start
    /// it with one (`let mut n = 0;`).
    /// Reads in the arguments of one C call (`getchar()`, this function):
    /// gcc on x86-64 does the last argument first, gcc on AArch64 and clang
    /// the first one, as Rust does. Do them before the call, into locals, in
    /// the order of gcc on x86-64 unless the cases' output shows the other.
    pub fn fscanf(f: &File, fmt: &[u8], places: &mut [In]) -> i32 {
        let mut next = || super::getc(f);
        let mut back = || f.put_back();
        let mut peek = || f.peek();
        super::scan(&mut next, &mut back, &mut peek, fmt, places)
    }

    /// `getline(&line, &cap, f)`: puts the next line into `line` with its
    /// `\n` (the last line may have none; a NUL byte stays in it) and gives
    /// its length, or -1 at the end of the input, with `line` as it was.
    /// `char *line = NULL; size_t cap = 0;` is `let mut line = Vec::new();
    /// let mut cap = 0;`; `cap` grows as glibc's does.
    /// Reads in the arguments of one C call (`getchar()`, this function):
    /// gcc on x86-64 does the last argument first, gcc on AArch64 and clang
    /// the first one, as Rust does. Do them before the call, into locals, in
    /// the order of gcc on x86-64 unless the cases' output shows the other.
    pub fn getline(line: &mut Vec<u8>, cap: &mut usize, f: &File) -> isize {
        if *cap == 0 {
            *cap = 120;
        }
        let mut part = f.line_part();
        if part.is_empty() {
            return EOF as isize;
        }
        line.clear();
        while !part.is_empty() {
            line.extend_from_slice(&part);
            // Room for the NUL; twice the size at least when it grows.
            if line.len() + 1 > *cap {
                *cap = (line.len() + 1).max(2 * *cap);
            }
            if line.last() == Some(&b'\n') {
                break;
            }
            part = f.line_part();
        }
        line.len() as isize
    }
}
