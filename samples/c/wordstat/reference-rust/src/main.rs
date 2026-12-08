//! wordstat: line, word and byte counts plus a word frequency report.
//! Hand translation of main.c; table.rs and strbuf.rs mirror table.c and
//! strbuf.c. Arguments, file names and words are handled as raw bytes, like
//! the C program does.

mod strbuf;
mod table;

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::process::ExitCode;

use strbuf::StrBuf;
use table::{Entry, Table};

struct Options {
    top: i64,
    keep_case: bool,
    output: Option<Vec<u8>>,
    files: Vec<Vec<u8>>,
}

#[derive(Default)]
struct Stats {
    lines: i64,
    words: i64,
    chars: i64,
    bytes: i64,
}

/// What parse_args decided (its C return values 0, 1 and 2).
enum Parsed {
    Run(Options),
    Help,
    Usage,
}

/// An option that takes a value came last on the command line.
struct MissingValue;

const USAGE_TEXT: &str = "usage: wordstat [-c] [-n TOP] [-o FILE] [FILE...]\n\
Counts lines, words, chars and bytes and lists the most frequent words.\n\
With no FILE, or when FILE is -, reads standard input.\n";

/// Writes one line `wordstat: <before> '<arg>'<after>` to stderr; `arg` is
/// written as raw bytes, like printf's `%s`.
fn complain(before: &str, arg: &[u8], after: &str) {
    let mut line = format!("wordstat: {before} '").into_bytes();
    line.extend_from_slice(arg);
    line.extend_from_slice(b"'");
    line.extend_from_slice(after.as_bytes());
    line.push(b'\n');
    let _ = io::stderr().write_all(&line);
}

fn usage_error(before: &str, arg: &[u8], after: &str) -> Parsed {
    complain(before, arg, after);
    Parsed::Usage
}

/// ASCII letters and digits; every byte >= 0x80 so UTF-8 text stays in words.
fn is_word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c >= 0x80
}

/// Accepts exactly what `strtol(s, &end, 10)` accepts with the checks in
/// main.c: leading C whitespace, an optional sign, at least one digit, nothing
/// after the digits, no overflow, and no negative value.
fn parse_count(s: &[u8]) -> Option<i64> {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let negative = match s.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let digits = &s[i..];
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut v: i64 = 0;
    for &c in digits {
        v = v.checked_mul(10)?.checked_add(i64::from(c - b'0'))?;
    }
    if negative && v != 0 {
        None
    } else {
        Some(v)
    }
}

/// If `argv[*i]` is option `-s` / `--long`, returns its value (`-sVAL`,
/// `--long=VAL` or the next argument, which is then consumed), or
/// `Err(MissingValue)` when there is no next argument. Returns `None` when the
/// argument is some other option.
fn take_value<'a>(
    argv: &'a [Vec<u8>],
    i: &mut usize,
    short: u8,
    long: &[u8],
) -> Option<Result<&'a [u8], MissingValue>> {
    let arg = argv[*i].as_slice();
    let n = long.len();
    if arg[1] == short {
        if arg.len() > 2 {
            return Some(Ok(&arg[2..]));
        }
    } else if arg.starts_with(long) && (arg.len() == n || arg[n] == b'=') {
        if arg.len() > n {
            return Some(Ok(&arg[n + 1..]));
        }
    } else {
        return None;
    }
    if *i + 1 >= argv.len() {
        return Some(Err(MissingValue));
    }
    *i += 1;
    Some(Ok(argv[*i].as_slice()))
}

fn parse_args(argv: &[Vec<u8>]) -> Parsed {
    let mut opt = Options {
        top: 10,
        keep_case: false,
        output: None,
        files: Vec::new(),
    };
    let mut only_files = false;

    let mut i = 1;
    while i < argv.len() {
        let arg = argv[i].as_slice();
        if only_files || arg.first() != Some(&b'-') || arg.len() == 1 {
            opt.files.push(arg.to_vec());
        } else if arg == b"--" {
            only_files = true;
        } else if arg == b"-h" || arg == b"--help" {
            let _ = io::stdout().write_all(USAGE_TEXT.as_bytes());
            return Parsed::Help;
        } else if arg == b"-c" || arg == b"--case" {
            opt.keep_case = true;
        } else if let Some(val) = take_value(argv, &mut i, b'o', b"--output") {
            let Ok(val) = val else {
                return usage_error("option", arg, " needs a value");
            };
            opt.output = Some(val.to_vec());
        } else if let Some(val) = take_value(argv, &mut i, b'n', b"--top") {
            let Ok(val) = val else {
                return usage_error("option", arg, " needs a value");
            };
            match parse_count(val) {
                Some(top) => opt.top = top,
                None => return usage_error("invalid number", val, ""),
            }
        } else {
            return usage_error("unknown option", arg, "");
        }
        i += 1;
    }
    Parsed::Run(opt)
}

fn count_text(text: &[u8], opt: &Options, st: &mut Stats, t: &mut Table, word: &mut StrBuf) {
    let end = text.len();

    st.bytes += text.len() as i64;
    for &c in text {
        if c == b'\n' {
            st.lines += 1;
        }
        if c & 0xC0 != 0x80 {
            st.chars += 1;
        }
    }
    if text.last().is_some_and(|&c| c != b'\n') {
        st.lines += 1; // a last line without a newline still counts
    }

    let mut p = 0;
    while p < end {
        if !is_word_byte(text[p]) {
            p += 1;
            continue;
        }
        // An apostrophe between word bytes joins them: don't, it's.
        let start = p;
        while p < end
            && (is_word_byte(text[p])
                || (text[p] == b'\'' && p + 1 < end && is_word_byte(text[p + 1])))
        {
            p += 1;
        }
        st.words += 1;

        word.reset();
        word.append(&text[start..p]);
        if !opt.keep_case {
            word.as_bytes_mut().make_ascii_lowercase();
        }
        t.add(word.as_bytes());
    }
}

/// Most frequent first; equal counts in byte order of the word.
fn by_count(x: &Entry, y: &Entry) -> Ordering {
    y.count.cmp(&x.count).then_with(|| x.word.cmp(y.word))
}

fn print_report(out: &mut impl Write, st: &Stats, list: &[Entry], top: i64) -> io::Result<()> {
    let n = list.len();
    writeln!(out, "lines  {:8}", st.lines)?;
    writeln!(out, "words  {:8}", st.words)?;
    writeln!(out, "chars  {:8}", st.chars)?;
    writeln!(out, "bytes  {:8}", st.bytes)?;
    writeln!(out, "unique {:8}", n)?;
    if n == 0 || top == 0 {
        return Ok(());
    }
    let top = usize::try_from(top).map_or(n, |top| top.min(n));

    writeln!(out, "\nmost frequent ({top}):")?;
    for (i, e) in list[..top].iter().enumerate() {
        write!(out, "{:4}. ", i + 1)?;
        out.write_all(e.word)?;
        // printf's %-12s pads to 12 bytes, not 12 characters.
        let pad = 12usize.saturating_sub(e.word.len());
        let percent = 100.0 * e.count as f64 / st.words as f64;
        writeln!(out, "{:pad$} {:5} {:6.2}%", "", e.count, percent)?;
    }
    Ok(())
}

fn write_list(path: &[u8], list: &[Entry]) -> io::Result<()> {
    let mut fp = BufWriter::new(File::create(OsStr::from_bytes(path))?);
    for e in list {
        fp.write_all(e.word)?;
        writeln!(fp, "\t{}", e.count)?;
    }
    fp.flush()
}

fn main() -> ExitCode {
    let argv: Vec<Vec<u8>> = std::env::args_os().map(OsStringExt::into_vec).collect();
    let mut opt = match parse_args(&argv) {
        Parsed::Run(opt) => opt,
        Parsed::Help => return ExitCode::SUCCESS,
        Parsed::Usage => return ExitCode::from(2),
    };
    if opt.files.is_empty() {
        opt.files.push(b"-".to_vec());
    }

    let mut st = Stats::default();
    let mut words = Table::new(16);
    let mut text = StrBuf::new();
    let mut word = StrBuf::new();
    for name in &opt.files {
        text.reset();
        let read = if name.as_slice() == b"-" {
            text.read_file(&mut io::stdin().lock())
        } else {
            match File::open(OsStr::from_bytes(name)) {
                Ok(mut fp) => text.read_file(&mut fp),
                Err(_) => {
                    complain("cannot open", name, "");
                    return ExitCode::from(1);
                }
            }
        };
        if read.is_err() {
            complain("cannot read", name, "");
            return ExitCode::from(1);
        }
        count_text(text.as_bytes(), &opt, &mut st, &mut words, &mut word);
    }

    let mut list = words.list();
    list.sort_unstable_by(by_count);
    let mut out = io::stdout().lock();
    // Like printf in the C version, a failed write to stdout is not an error.
    let _ = print_report(&mut out, &st, &list, opt.top).and_then(|()| out.flush());

    let mut status = 0;
    if let Some(path) = &opt.output {
        if write_list(path, &list).is_err() {
            complain("cannot write", path, "");
            status = 1;
        }
    }
    ExitCode::from(status)
}
