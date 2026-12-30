//! `System.in`, `System.out`, `Scanner` and the readers against JDK 25: the
//! programs of `JvmIo.java`, which wrote `expected_io.rs`.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::{Cases, Digest, Fails, Rng, js, jvm, ok, res, rs};
use jvm::{
    Array, BufferedReader, InputStream, InputStreamReader, JString, PrintStream, Reader, Scanner,
    StringReader, Throwable, for_tests,
};

include!("expected_io.rs");

// ---------------------------------------------------- what is outside

/// A file, or with a `most` a terminal that gives so many bytes at a time.
struct Source {
    all: Vec<u8>,
    most: usize,
    at: Rc<Cell<usize>>,
}

impl Read for Source {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let rest = &self.all[self.at.get()..];
        let mut n = to.len().min(rest.len());
        if self.most > 0 {
            n = n.min(self.most);
        }
        to[..n].copy_from_slice(&rest[..n]);
        self.at.set(self.at.get() + n);
        Ok(n)
    }
}

/// As `System.in`, and how many bytes it has read.
fn source(all: impl Into<Vec<u8>>, most: usize) -> (InputStream, Rc<Cell<usize>>) {
    let at = Rc::new(Cell::new(0));
    let all = all.into();
    let source = Source {
        all,
        most,
        at: at.clone(),
    };
    (for_tests::input(source), at)
}

fn input(all: &str) -> InputStream {
    source(all, 0).0
}

/// A pipe: the parts come one after another, and each is waited for.
struct Pipe {
    all: Vec<u8>,
    /// They begin again after the last one.
    sizes: Vec<usize>,
    /// Whether it breaks at its end.
    fails: bool,
    at: usize,
    left: usize,
    /// How many parts have come.
    came: Rc<Cell<usize>>,
}

impl Read for Pipe {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            let rest = self.all.len() - self.at;
            if rest == 0 && self.fails {
                return Err(std::io::Error::other("broken"));
            }
            if rest > 0 {
                let came = self.came.replace(self.came.get() + 1);
                self.left = self.sizes[came % self.sizes.len()].min(rest);
            }
        }
        let n = to.len().min(self.left);
        to[..n].copy_from_slice(&self.all[self.at..][..n]);
        self.at += n;
        self.left -= n;
        Ok(n)
    }
}

impl Pipe {
    fn new(all: impl Into<Vec<u8>>, sizes: &[usize]) -> Pipe {
        Pipe {
            all: all.into(),
            sizes: sizes.to_vec(),
            fails: false,
            at: 0,
            left: 0,
            came: Rc::default(),
        }
    }
}

/// `System.in` as such a pipe, and how many parts have come.
pub(super) fn pipe(all: impl Into<Vec<u8>>, sizes: &[usize]) -> (InputStream, Rc<Cell<usize>>) {
    let pipe = Pipe::new(all, sizes);
    let came = pipe.came.clone();
    (for_tests::piped_input(pipe), came)
}

/// One that breaks at its end.
pub(super) fn broken_pipe(all: &str, sizes: &[usize]) -> InputStream {
    let mut pipe = Pipe::new(all, sizes);
    pipe.fails = true;
    for_tests::piped_input(pipe)
}

/// What is out.
#[derive(Clone, Default)]
pub(super) struct Sink(Rc<RefCell<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Sink {
    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    /// The bytes from `from` on, each a char.
    pub fn from(&self, from: usize) -> String {
        latin(&self.0.borrow()[from..])
    }
}

pub(super) fn latin(bytes: &[u8]) -> String {
    bytes.iter().copied().map(char::from).collect()
}

/// A long text by its ends.
pub(super) fn brief(s: &JString) -> String {
    let n = s.length();
    if n <= 50 {
        return rs(s);
    }
    let part = |a, b| rs(&s.substring(a, b).unwrap());
    format!("{}..{}{n}", part(0, 20), part(n - 20, n))
}

pub(super) fn brief_bytes(bytes: &[u8]) -> String {
    brief(&latin(bytes).as_str().into())
}

pub(super) fn pick<T: Copy>(r: &mut Rng, xs: &[T]) -> T {
    xs[r.below(xs.len() as u64) as usize]
}

pub(super) fn below(r: &mut Rng, n: u64) -> usize {
    r.below(n) as usize
}

pub(super) fn runs((start, runs, want): (u64, u32, u64), run: fn(&mut Rng, &mut Digest)) {
    let (mut r, mut d) = (Rng(start), Digest::new());
    for _ in 0..runs {
        run(&mut r, &mut d);
    }
    assert_eq!(d.0, want, "JVM_TRACE=1 prints the lines");
}

// ------------------------------------------------------------- printing

pub(super) fn units(r: &mut Rng) -> JString {
    let mut b = Vec::new();
    for _ in 0..r.below(5) {
        b.push(pick(
            r,
            &[
                0x61, 0x62, 0x0A, 0xAC00, 0xE9, 0xD83D, 0xDE00, 0xD83D, 0xDE00,
            ],
        ));
    }
    let times = if r.below(20) == 0 { 300 } else { 1 };
    JString::from_units(&b.repeat(times))
}

fn print_run(r: &mut Rng, d: &mut Digest) {
    let sink = Sink::default();
    let p = for_tests::output(sink.clone());
    for _ in 0..20 {
        let (before, op) = (sink.len(), r.below(14));
        let mut got = String::new();
        match op {
            0..=2 => p.print(&units(r)),
            3 => p.print(&pick::<u16>(r, &[0x61, 0x0A, 0xAC00, 0xD83D, 0xDE00])),
            4 => p.println(&units(r)),
            5 => {
                let (s, i) = (units(r), r.below(100) as i32);
                p.printf("%s|%d%n", &jvm::values!(s, i)).unwrap();
            }
            6 => _ = p.append(&units(r)).append(&0xD83D_u16),
            7 => p.write(pick(r, &[65, 10, 256 + 66, 200])),
            8 => (0..r.below(300)).for_each(|_| p.write(66)),
            9 => p.flush(),
            10 => got = p.check_error().to_string(),
            11 => p.print_chars(&units(r).to_char_array()),
            12 => p.println_chars(&units(r).to_char_array()),
            _ => {
                if r.below(5) == 0 {
                    p.close();
                }
            }
        }
        let new = brief(&sink.from(before).as_str().into());
        d.add(&format!("{op}{got}@{}{new}", sink.len()));
    }
}

#[test]
fn printing_matches_the_jdk() {
    runs(PRINT_SWEEP, print_run);
}

/// What is out after the program, without a flush of its own.
fn printed(body: impl FnOnce(&PrintStream)) -> String {
    let sink = Sink::default();
    body(&for_tests::output(sink.clone()));
    sink.from(0)
}

pub(super) const HIGH: u16 = 0xD83D;
pub(super) const LOW: u16 = 0xDE00;

/// `half("a")` is `"a\uD83D"`.
pub(super) fn half(before: &str) -> JString {
    JString::from(before).concat(JString::from_units(&[HIGH]))
}

/// A terminal that writes a mark to the screen where the program waits.
struct Asked {
    lines: std::vec::IntoIter<&'static str>,
    screen: Sink,
}

impl Read for Asked {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        self.screen.write_all(b"<")?;
        let line = self.lines.next().unwrap_or_default().as_bytes();
        to[..line.len()].copy_from_slice(line);
        self.screen.write_all(line)?;
        Ok(line.len())
    }
}

#[test]
fn printed_text_is_out_as_in_the_jdk() {
    let mut c = Cases::of(PRINT_CASES);
    c.case("a pair in halves", || {
        printed(|p| {
            for c in js("a\u{1F600}b\u{AC00}").to_char_array() {
                p.print(&c);
            }
        })
    });
    c.case("half and then other text", || {
        printed(|p| {
            p.print(&HIGH);
            p.print("a");
            p.print(&half(""));
            p.print("");
            p.println("");
            p.print(&half("b"));
            p.printf("%d", &jvm::values!(1)).unwrap();
            p.print(&HIGH);
            p.print(&HIGH);
            p.print(&LOW);
            p.print(&LOW);
        })
    });
    c.case("half and nothing more", || printed(|p| p.print(&half("a"))));
    c.case("half and a flush", || {
        printed(|p| {
            p.print(&half("a"));
            p.flush();
            p.print(&LOW);
        })
    });
    c.case("half and a byte", || {
        printed(|p| {
            p.print(&HIGH);
            p.write(65);
            p.flush();
            p.print(&LOW);
        })
    });
    c.case("half and the end of the stream", || {
        printed(|p| {
            p.print(&half("a"));
            p.close();
            p.print("b");
        })
    });
    let none: Option<Array<u16>> = None;
    c.case("arrays of char", || {
        printed(|p| {
            p.print_chars(&Array::of([0x61, HIGH]));
            p.println_chars(&Some(Array::of([LOW])));
            p.print_chars(&Array::of([]));
            p.println_chars(&Array::of([]));
            p.print(res(caught(|| p.print_chars(&none))).as_str());
            p.print(res(caught(|| p.println_chars(&none))).as_str());
            p.close();
            p.print("no");
        })
    });
    c.case("no array of char on a closed stream", || {
        let p = for_tests::output(Sink::default());
        p.close();
        let print = res(caught(|| p.print_chars(&none)));
        print + &res(caught(|| p.println_chars(&none)))
    });
    c.case("bytes wait for text, a line or a flush", || {
        printed(|p| {
            p.write(65);
            p.print("");
            p.print("b");
            p.write(66);
            p.write(10);
            p.write(67);
            p.append(&None::<JString>).append(&0x64_u16);
            p.write(68);
            p.flush();
            p.write(69);
        })
    });
    c.case("a format that fails", || {
        let out = printed(|p| {
            let e = p.printf("a%d-%d", &jvm::values!(1, "x")).unwrap_err();
            p.print(&JString::from("!").concat(e.get_message().unwrap()));
            p.close();
            p.printf("%d", &jvm::values!("x")).unwrap();
            p.println("after");
            p.flush();
        });
        out + " ok"
    });
    c.case("checkError", || {
        let p = for_tests::output(Sink::default());
        p.print("a");
        let mut b = p.check_error().to_string();
        p.close();
        b += &p.check_error().to_string();
        p.close();
        p.print("");
        b + &p.check_error().to_string()
    });
    c.case("what is out before the program waits", || {
        let screen = Sink::default();
        let p = for_tests::output(screen.clone());
        let s = Scanner::new(for_tests::input(Asked {
            lines: vec!["Ann\n", "x\n", "7\n", "y\n"].into_iter(),
            screen: screen.clone(),
        }));
        p.print("Name? ");
        let name = s.next_line().unwrap();
        p.printf("Hello, %s. Age? ", &jvm::values!(name)).unwrap();
        while !s.has_next_int() {
            p.print(format!("No: {}? ", s.next().unwrap()).as_str());
        }
        p.print(format!("{}.", s.next_int().unwrap()).as_str());
        p.print(" More? ");
        p.print(format!("[{}]", s.next_line().unwrap()).as_str());
        p.print(format!("[{}] ", s.next_line().unwrap()).as_str());
        p.println(&s.has_next_line());
        p.println(&s.has_next());
        screen.from(0)
    });
    c.report();
}

/// The exception that is thrown, or nothing.
pub(super) fn caught(body: impl FnOnce()) -> Result<&'static str, Throwable> {
    jvm::attempt(|| {
        body();
        Ok("")
    })
}

/// A stdout nobody reads any more is no exception, as in Java.
#[test]
fn a_failed_write_is_only_seen_by_check_error() {
    struct Broken;

    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let p = for_tests::output(Broken);
    assert!(!p.check_error());
    p.println("a");
    p.printf("%d", &jvm::values!(1)).unwrap();
    assert!(p.check_error());
}

// ------------------------------------------------------------- decoding

fn utf8_run(r: &mut Rng, d: &mut Digest) {
    const BYTES: [u8; 20] = [
        0x41, 0x0A, 0x80, 0xBF, 0x90, 0x9F, 0xA0, 0x8F, 0xC0, 0xC2, 0xDF, 0xE0, 0xE1, 0xED, 0xEF,
        0xF0, 0xF1, 0xF4, 0xF5, 0xFF,
    ];
    let b: Vec<u8> = (0..r.below(12)).map(|_| pick(r, &BYTES)).collect();
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    let (from, _) = source(b, below(r, 4));
    d.add(&(hex + &rs(&all(&InputStreamReader::new(from)))));
}

fn all(from: &Reader) -> JString {
    let mut units = Vec::new();
    loop {
        match from.read().unwrap() {
            -1 => return JString::from_units(&units),
            c => units.push(c as u16),
        }
    }
}

#[test]
fn bytes_are_decoded_as_by_the_jdk() {
    runs(UTF8_SWEEP, utf8_run);
}

// -------------------------------------------------------------- numbers

fn digits(r: &mut Rng, n: usize) -> String {
    let digit = |_| char::from(b'0' + r.below(10) as u8);
    (0..n).map(digit).collect()
}

fn number_run(r: &mut Rng, d: &mut Digest) {
    let mut b = String::new();
    if r.below(3) == 0 {
        for _ in 0..1 + r.below(7) {
            b += pick(
                r,
                &[
                    "0", "1", "12", "9", ",", ".", "-", "+", "e", "E", "0", "345",
                ],
            );
        }
    } else {
        b += pick(r, &["", "", "", "-", "+"]);
        let n = 1 + below(r, 3);
        b += &digits(r, n);
        let groups = r.below(5) * r.below(2);
        for _ in 0..groups {
            b.push(',');
            b += &digits(r, 3);
        }
        if r.below(3) == 0 {
            let n = below(r, 18);
            b += &digits(r, n);
        }
        if r.below(3) == 0 {
            b.push('.');
            let n = below(r, 4);
            b += &digits(r, n);
        }
        if r.below(5) == 0 {
            b += pick(r, &["e", "E", "e-", "e+", "p"]);
            let n = below(r, 4);
            b += &digits(r, n);
        }
    }
    if r.below(6) == 0 {
        let at = below(r, b.len() as u64 + 1);
        let other = pick(
            r,
            &[
                "\u{663}",
                "\u{FF15}",
                "\u{1D7CF}",
                "\u{221E}",
                "NaN",
                "Infinity",
                "x",
                "0x",
                "\u{A0}",
                "\u{66B}",
                "d",
                "f",
                "_",
                "\u{10D83D}",
            ],
        );
        if r.below(3) == 0 {
            b.clear();
        }
        b.insert_str(at.min(b.len()), other);
    }
    let s = || Scanner::from_text(js(&b));
    let double = res(s().next_double().map(jvm::double::to_string));
    d.add(&format!(
        "{b} {}{}{double}{}{}{}",
        res(s().next_int()),
        res(s().next_long()),
        s().has_next_int(),
        s().has_next_long(),
        s().has_next_double()
    ));
}

#[test]
fn numbers_are_read_as_by_the_jdk() {
    runs(NUMBER_SWEEP, number_run);
}

// -------------------------------------------------------------- reading

fn random_input(r: &mut Rng) -> String {
    let mut b = String::new();
    let (pad, n) = (r.below(16), r.below(30));
    let at = if n > 0 { r.below(n) } else { 0 };
    for i in (0..n).rev() {
        if i == at {
            let (part, times) = match pad {
                0 => ("z", 1000 + below(r, 60)),
                1 => ("\u{AC00}", 2700 + below(r, 80)),
                2 => ("line of text\n", 600 + below(r, 100)),
                3 => (" ", 1000 + below(r, 60)),
                4 => ("12 \u{1F600} ", 100 + below(r, 1000)),
                _ => ("", 0),
            };
            b += &part.repeat(times);
        }
        b += pick(
            r,
            &[
                "a",
                "bc",
                "-12",
                "7",
                "2147483648",
                "1,234",
                "0.5",
                "1e3",
                "true",
                "FALSE",
                "\u{AC00}\u{B098}",
                "\u{1F600}",
                "x,y",
                "1,2",
                ",",
                "\u{663}",
                "",
            ],
        );
        b += pick(
            r,
            &[
                " ", " ", "\n", "\n", "\r\n", "\r", "\t", "  ", "\n\n", "\u{1C}", "\u{A0}",
                "\u{85}", "\u{2028}", " \n ", "\r\r\n", "",
            ],
        );
    }
    b
}

fn has(found: Result<bool, Throwable>) -> String {
    res(found)
}

fn scanner_step(r: &mut Rng, s: &Scanner) -> String {
    let look = |look: fn(&Scanner) -> bool| has(jvm::attempt(|| Ok(look(s))));
    match r.below(19) {
        0..=2 => "next".to_string() + &res(s.next().map(|t| brief(&t))),
        3..=6 => "line".to_string() + &res(s.next_line().map(|t| brief(&t))),
        7..=9 => "int".to_string() + &res(s.next_int()),
        10 => "long".to_string() + &res(s.next_long()),
        11 => "double".to_string() + &res(s.next_double().map(jvm::double::to_string)),
        12 => "boolean".to_string() + &res(s.next_boolean()),
        13 => "hasNext".to_string() + &look(Scanner::has_next),
        14 => "hasNextLine".to_string() + &look(Scanner::has_next_line),
        15 => "hasNextInt".to_string() + &look(Scanner::has_next_int),
        16 => "hasNextLong".to_string() + &look(Scanner::has_next_long),
        17 if r.below(2) == 0 => "hasNextDouble".to_string() + &look(Scanner::has_next_double),
        17 => "hasNextBoolean".to_string() + &look(Scanner::has_next_boolean),
        _ if r.below(6) > 0 => String::new(),
        _ => {
            s.close();
            "close".into()
        }
    }
}

fn reader_step(r: &mut Rng, from: &Reader, lines: Option<&BufferedReader>, ready: bool) -> String {
    let op = r.below(8);
    if let (0..=3, Some(lines)) = (op, lines) {
        return "readLine".to_string() + &res(lines.read_line().map(|l| l.map(|l| brief(&l))));
    }
    match op {
        0..=5 => "read".to_string() + &res(from.read()),
        6 if ready => "ready".to_string() + &res(from.ready()),
        6 => {
            let c = Array::new(pick(r, &[0, 1, 2, 10, 100, 9000])).unwrap();
            let n = res(from.read_into(&c));
            "chars".to_string() + &n + &brief(&JString::from_char_array(&c))
        }
        _ if r.below(8) > 0 => String::new(),
        _ => "close".to_string() + &res(from.close().map(|()| "")),
    }
}

fn stream_step(r: &mut Rng, from: &InputStream) -> String {
    let bytes = |b: &Array<i8>| brief_bytes(&b.into_iter().map(|b| b as u8).collect::<Vec<_>>());
    match r.below(8) {
        0..=4 => "byte".to_string() + &res(from.read()),
        5 | 6 => {
            let b = Array::new(pick(r, &[0, 1, 5, 100, 9000])).unwrap();
            let n = res(from.read_into(&b));
            "bytes".to_string() + &n + &bytes(&b)
        }
        _ => match r.below(16) {
            0 => "all".to_string() + &res(from.read_all_bytes().map(|b| bytes(&b))),
            1 => "close".to_string() + &res(from.close().map(|()| "")),
            _ => String::new(),
        },
    }
}

enum Any {
    Scanner(Scanner),
    Lines(BufferedReader),
    Reader(Reader),
    Stream,
}

const PARTS: [usize; 9] = [1, 100, 3000, 8191, 8192, 8192, 8193, 16384, 70000];

/// Up to three readers of one `System.in`, each of which keeps what it read
/// ahead.
fn scan_run(r: &mut Rng, d: &mut Digest) {
    let most = pick(r, &[0, 0, 0, 0, 1, 5, 100, 1000, -1, -1]);
    let ready = most == 0 && r.below(4) == 0;
    let input = random_input(r);
    let (from, at) = match usize::try_from(most) {
        Ok(most) => source(input, most),
        Err(_) => {
            let sizes = [(); 3].map(|()| pick(r, &PARTS));
            pipe(input + &random_input(r), &sizes)
        }
    };
    let decoded = || InputStreamReader::new(from.clone());
    let mut readers = Vec::new();
    for _ in 0..25 {
        let got = if readers.is_empty() || (readers.len() < 3 && r.below(12) == 0) {
            let kind = r.below(7);
            readers.push(match kind {
                0..=2 => Any::Scanner(Scanner::new(from.clone())),
                3 => Any::Lines(BufferedReader::new(decoded())),
                4 => Any::Reader(decoded()),
                5 => {
                    let size = 1 + r.below(20) as i32;
                    Any::Lines(BufferedReader::with_size(decoded(), size).unwrap())
                }
                _ => Any::Stream,
            });
            format!("new{kind}")
        } else {
            match &readers[below(r, readers.len() as u64)] {
                Any::Scanner(s) => scanner_step(r, s),
                Any::Lines(lines) => reader_step(r, lines, Some(lines), ready),
                Any::Reader(reader) => reader_step(r, reader, None, ready),
                Any::Stream => stream_step(r, &from),
            }
        };
        // `ready` reads ahead of the JDK.
        d.add(&match ready {
            true => got,
            false => format!("{got}@{}", at.get()),
        });
    }
}

#[test]
fn readers_of_one_input_match_the_jdk() {
    runs(SCAN_SWEEP, scan_run);
}

fn look(s: &Scanner, look: fn(&Scanner) -> bool) -> String {
    has(jvm::attempt(|| Ok(look(s))))
}

/// The results, one after another.
fn row<const N: usize>(results: [String; N]) -> String {
    results.concat()
}

#[test]
fn small_inputs_are_read_as_by_the_jdk() {
    let mut c = Cases::of(INPUT_CASES);
    let double = |s: &Scanner| res(s.next_double().map(jvm::double::to_string));
    c.case("a Scanner at its end", || {
        let s = Scanner::from_text("12 abc 2147483648 7");
        row([
            res(s.next_int()),
            res(s.next_int()),
            res(s.next()),
            res(s.next_int()),
            res(s.next_long()),
            double(&s),
            res(s.next_int()),
            res(s.next()),
            res(s.next_line()),
            res(s.next_boolean()),
            double(&s),
            s.has_next().to_string(),
            s.has_next_line().to_string(),
            s.has_next_int().to_string(),
            s.has_next_boolean().to_string(),
        ])
    });
    c.case("a closed Scanner", || {
        let s = Scanner::from_text("12 abc");
        s.close();
        s.close();
        row([
            res(s.next_int()),
            res(s.next()),
            res(s.next_line()),
            look(&s, Scanner::has_next),
            look(&s, Scanner::has_next_line),
            look(&s, Scanner::has_next_int),
            double(&s),
            look(&s, Scanner::has_next_boolean),
        ])
    });
    c.case("a line that hasNextLine has seen", || {
        let mut b = String::new();
        for then in 0..6 {
            let s = Scanner::from_text("5 6\nab");
            s.has_next_line();
            match then {
                1 => _ = s.has_next(),
                2 => _ = s.has_next_int(),
                3 => _ = s.next(),
                4 => _ = s.next_line(),
                5 => s.close(),
                _ => {}
            }
            s.close();
            let looks = look(&s, Scanner::has_next_line).len();
            let token = match then {
                0 => res(s.next_int()).len(),
                _ => res(s.next()).len(),
            };
            let line = res(s.next_line());
            b += &format!("{looks}{token}{line}{} ", res(s.next_line()).len());
        }
        b
    });
    c.case("a character after the end", || {
        let r = InputStreamReader::new(input("abc"));
        let first = res(r.read());
        r.close().unwrap();
        row([
            first,
            ok("closed"),
            res(r.read_into(&Array::new(1).unwrap())),
            res(r.ready()),
            res(r.read()),
            res(r.read()),
        ])
    });
    c.case("a number, then a line", || {
        let s = Scanner::from_text("5\nAnn Lee\n6  \r\nBob\n");
        let line = || format!("[{}]", s.next_line().unwrap());
        let int = || s.next_int().unwrap().to_string();
        row([int(), line(), line(), int(), line(), line()])
    });
    c.case("a wrong number is still there", || {
        let s = Scanner::from_text("  x1\n 2 3");
        let mut b = String::new();
        while s.has_next_line() {
            b += &format!("{}[{}]", res(s.next_int()), s.next_line().unwrap());
        }
        b
    });
    c.case("a new Scanner for each question", || {
        let from = input("one\ntwo\nthree\n");
        let (a, c) = (Scanner::new(from.clone()), Scanner::new(from));
        let line = || s_text(a.next_line());
        row([
            line(),
            res(c.next_line()),
            line(),
            c.has_next().to_string(),
            a.has_next().to_string(),
        ])
    });
    c.case("a new Scanner after the first is closed", || {
        let (from, at) = source("one\ntwo\n", 4);
        let a = Scanner::new(from.clone());
        let first = s_text(a.next_line());
        a.close();
        let c = Scanner::new(from.clone());
        let lines = BufferedReader::new(InputStreamReader::new(from.clone()));
        row([
            first,
            c.has_next_line().to_string(),
            res(c.next_line()),
            res(from.read()),
            res(lines.read_line()),
            at.get().to_string(),
        ])
    });
    c.case("the end of a line", || {
        let mut b = String::new();
        for t in [
            "",
            "\n",
            "a",
            "a\n",
            "a\n\n",
            "\r",
            "a\r\nb\rc\n\rd",
            "a\u{85}b\u{2028}c\u{2029}",
            "a\u{C}b\u{B}c",
        ] {
            let s = Scanner::from_text(t);
            while s.has_next_line() {
                b += &format!("[{}]", s.next_line().unwrap());
            }
            b.push('/');
            let r = BufferedReader::new(StringReader::new(t));
            while let Some(line) = r.read_line().unwrap() {
                b += &format!("[{line}]");
            }
            b.push(' ');
        }
        b
    });
    c.case("readers of a text", || {
        let chars = |n| Array::new(n).unwrap();
        let t = StringReader::new("a\r\nb");
        let c = chars(3);
        let text = row([
            res(t.read()),
            res(t.read_into(&c)),
            res(t.ready()),
            res(t.read()),
            res(t.ready()),
            res(t.read_into(&chars(0))),
            res(t.read_into(&c)),
        ]);
        t.close().unwrap();
        t.close().unwrap();
        let closed = row([
            res(t.read()),
            res(t.ready()),
            res(t.read_into(&chars(0))),
            " ".into(),
        ]);
        let r = BufferedReader::new(StringReader::new("a\r\nb\rc"));
        let lines = row([
            res(r.read_line()),
            res(r.read()),
            res(r.read_line()),
            res(r.read_line()),
            res(r.ready()),
            res(r.read()),
            res(r.read_line()),
            " ".into(),
        ]);
        let one = BufferedReader::with_size(StringReader::new("x\r\ny"), 1).unwrap();
        let q = BufferedReader::with_size(one, 2).unwrap();
        let small = row([
            res(q.read_line()),
            res(q.ready()),
            res(q.read_into(&c)),
            JString::from_units(&[c.at(0)]).to_string(),
            res(q.read_into(&chars(0))),
        ]);
        q.close().unwrap();
        q.close().unwrap();
        let end = row([
            ok("closed"),
            res(q.read_line()),
            res(q.read()),
            res(q.ready()),
            res(q.read_into(&c)),
            res(BufferedReader::with_size(q.clone(), 0).map(|_| "")),
            res(BufferedReader::with_size(q, -1).map(|_| "")),
        ]);
        text + &closed + &lines + &small + &end
    });
    c.case("a closed System.in", || {
        let from = input("abc");
        let before = InputStreamReader::new(from.clone());
        let first = res(before.read());
        from.close().unwrap();
        from.close().unwrap();
        let bytes = |n| res(from.read_into(&Array::new(n).unwrap()));
        let closed = row([
            ok("closed"),
            res(from.read()),
            bytes(1),
            bytes(0),
            res(from.read_all_bytes().map(|b| b.length())),
            res(before.read()),
            res(before.read()),
            res(before.read()),
            res(before.ready()),
        ]);
        let after = InputStreamReader::new(from.clone());
        let late = row([res(after.ready()), res(after.read())]);
        after.close().unwrap();
        let end = row([
            ok("closed"),
            res(after.ready()),
            res(after.read()),
            res(after.read_into(&Array::new(0).unwrap())),
        ]);
        first + &closed + &late + &end
    });
    c.case("an array of char when the reading fails", || {
        let mut b = String::new();
        for (i, end) in [5, 8, 10, 10, 10].into_iter().enumerate() {
            let from = source(&"\u{1F600}abc\u{AC00}".as_bytes()[..end], 0).0;
            let below = InputStreamReader::new(from.clone());
            let over = |r: Reader, size| BufferedReader::with_size(r, size).unwrap();
            let r: Reader = match i {
                0 | 1 => below.clone(),
                2 | 3 => over(below.clone(), 3).into(),
                _ => over(over(below.clone(), 4).into(), 3).into(),
            };
            b += &res(r.read());
            match i {
                3 => from.close().unwrap(),
                _ => below.close().unwrap(),
            }
            b += "= ";
            for _ in 0..3 {
                let c = Array::new(5).unwrap();
                b += &res(r.read_into(&c));
                b += &format!("{} {} ", jvm::arrays::hash_code(&c), c.at(0));
            }
        }
        b
    });
    c.case("an array of byte when the reading fails", || {
        let mut b = String::new();
        for length in [10, 8191, 8192, 10000, 16383, 20000] {
            // A file that breaks: the read before has filled its room.
            let mut file = Pipe::new([b'a'; 8192], &[8192]);
            file.fails = true;
            let from = for_tests::input(file);
            let to = Array::<i8>::new(length).unwrap();
            b += &res(from.read());
            b += &res(from.read_into(&to));
            let n: i32 = to.to_vec().iter().map(|x| i32::from(*x)).sum();
            b += &format!("{}{} ", n / 97, res(from.read()));
        }
        b
    });
    let sizes: [&[usize]; 7] = [
        &[8191, 5],
        &[8192, 5],
        &[8193, 5],
        &[16384, 5],
        &[65536, 5],
        &[65537, 5],
        &[8192, 8192, 5],
    ];
    for sizes in sizes {
        let name = format!("what comes at once is not waited behind: {sizes:?}");
        c.case(&name, || {
            let mut b = String::new();
            for way in 0..4 {
                let (from, came) = pipe(vec![b'a'; sizes.iter().sum()], sizes);
                let mut reader = InputStreamReader::new(from.clone());
                if way == 3 {
                    reader = BufferedReader::new(reader).into();
                }
                let mut add = |got: String| b += &format!("{got}@{}", came.get());
                for _ in 0..5 {
                    add(match way {
                        0 | 1 => res(from.read_into(&Array::new(70000).unwrap())),
                        _ => res(reader.read_into(&Array::new(70000).unwrap())),
                    });
                    if way == 1 {
                        add(res(from.read()));
                    }
                }
                b += " ";
            }
            b
        });
    }
    c.case("bytes", || {
        let from = input("a\u{AC00}\n");
        let b = Array::new(2).unwrap();
        let into = |b: &Array<i8>| res(from.read_into(b));
        row([
            res(from.read()),
            into(&b),
            format!("{} {}", b.at(0), b.at(1)),
            into(&Array::new(0).unwrap()),
            res(from.read_all_bytes().map(|b| jvm::arrays::to_string(&b))),
            res(from.read()),
            into(&b),
            into(&Array::new(0).unwrap()),
            res(from.read_all_bytes().map(|b| b.length())),
        ])
    });
    c.report();
}

fn s_text(line: Result<JString, Throwable>) -> String {
    rs(&line.unwrap())
}

/// An error of the system is an `IOException` with the system's words, and
/// the end for a `Scanner`.
#[test]
fn a_failed_read_is_an_io_exception() {
    struct Folder;

    impl Read for Folder {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from_raw_os_error(21))
        }
    }

    let from = for_tests::input(Folder);
    let message = "!java.io.IOException: Is a directory";
    assert_eq!(res(from.read()), message);
    assert_eq!(res(from.read_all_bytes().map(|_| "")), message);
    let lines = BufferedReader::new(InputStreamReader::new(from.clone()));
    assert_eq!(res(lines.read_line()), message);
    assert!(!Scanner::new(from).has_next());
}

/// Copies are one reader, and two of the same input are two.
#[test]
fn copies_of_a_reader_are_the_same_one() {
    let from = input("a\nb\n");
    let lines = BufferedReader::new(InputStreamReader::new(from.clone()));
    let (copy, reader) = (lines.clone(), Reader::from(lines.clone()));
    assert_eq!(res(lines.read_line()), "=a");
    assert_eq!(res(reader.read()), "=98");
    assert_eq!(res(copy.read_line()), "=");
    assert!(copy.same(&lines) && reader.same(&lines));
    assert!(!lines.same(&BufferedReader::new(reader)));
    assert!(from.same(&from.clone()) && !from.same(&input("")));
    let s = Scanner::from_text("1 2");
    let t = s.clone();
    assert_eq!((res(s.next_int()), res(t.next_int())), ok_pair("1", "2"));
    assert!(s.same(&t) && !s.same(&Scanner::from_text("")));
    let out = jvm::system::out();
    assert!(out.same(&jvm::system::out()) && !out.same(&jvm::system::err()));
}

fn ok_pair(a: &str, b: &str) -> (String, String) {
    (ok(a), ok(b))
}

// ------------------------------------------------------------ arraycopy

#[test]
fn arrays_are_copied_as_by_the_jdk() {
    let mut c = Cases::of(COPY_CASES);
    for (name, _) in COPY_CASES {
        let place: Vec<i32> = name.split(' ').map(|n| n.parse().unwrap()).collect();
        fn copy<T: Clone + 'static>(from: &Array<T>, p: &[i32], to: &Array<T>) -> String {
            res(jvm::system::arraycopy(from, p[0], to, p[1], p[2]).map(|()| ""))
        }
        fn zeros<T: jvm::Initial + 'static>(p: &[i32]) -> String {
            copy(&Array::<T>::new(5).unwrap(), p, &Array::new(5).unwrap())
        }
        c.case(name, || {
            let p = &place;
            let (a, b) = (Array::of([1, 2, 3, 4, 5]), Array::new(5).unwrap());
            let s: Array<Option<JString>> =
                Array::of(["a", "b", "c", "", "e"].map(|s| (!s.is_empty()).then(|| s.into())));
            let shown = |a: &Array<i32>| jvm::arrays::to_string(a).to_string();
            row([
                copy(&a, p, &a),
                shown(&a),
                copy(&a, p, &b),
                shown(&b),
                copy(&s, p, &s),
                jvm::arrays::to_string(&s).to_string(),
                zeros::<bool>(p),
                zeros::<u16>(p),
                zeros::<i16>(p),
                zeros::<i64>(p),
                zeros::<f32>(p),
                zeros::<f64>(p),
                zeros::<Option<Array<i32>>>(p),
                copy(&Array::new(5).unwrap(), p, &Array::<i8>::new(4).unwrap()),
            ])
        });
    }
    c.report();
}

// -------------------------------------------------- programs of their own

/// The programs of `Program` in `JvmIo.java`.
fn program(name: &str) -> Result<(), Throwable> {
    use jvm::system::{err_print, err_println, input, out_print, out_println};
    match name {
        "halves" => {
            for c in js("a\u{1F600}b").to_char_array() {
                out_print(&c);
            }
            for c in js("\u{1F600}").to_char_array() {
                err_print(&c);
            }
        }
        "half" => {
            err_print(&half("").concat("e"));
            out_print(&half("a"));
        }
        "bytes" => {
            let out = jvm::system::out();
            out.write(65);
            out_print("b");
            for _ in 0..130 {
                out.write(67);
            }
        }
        "every way to write" => {
            use jvm::system::{
                err_flush, err_print_chars, err_println_chars, out_flush, out_print_chars,
                out_println_chars,
            };
            let chars = |c| Array::of([c]);
            out_print_chars(&chars(0x61));
            out_println_chars(&chars(0x62));
            jvm::printf!("%d%n", 1)?;
            err_print_chars(&chars(0x63));
            err_println_chars(&chars(0x64));
            jvm::eprintf!("%s", "e")?;
            jvm::system::out().write(65);
            out_flush();
            jvm::system::err().write(66);
            err_flush();
            out_print(&jvm::concat!("[", jvm::system::line_separator(), "]"));
            jvm::system::out().write(67);
            jvm::system::err().write(68);
            jvm::system::exit(3);
        }
        "a question" => {
            out_print("Name? ");
            // Not through the buffer that `print!` has.
            let direct = std::fs::File::options().append(true).open("/dev/stdout");
            direct.unwrap().write_all(b"<").unwrap();
            out_println(&Scanner::new(input()).next_line()?);
        }
        "encoding" => {
            let r = BufferedReader::new(InputStreamReader::new(input()));
            while let Some(line) = r.read_line()? {
                out_println(&line.concat(" ").concat(line.length().to_string()));
            }
        }
        "sum" => {
            let s = Scanner::new(input());
            let mut sum = 0_i64;
            while s.has_next_int() {
                sum = sum.wrapping_add(s.next_int()?.into());
            }
            out_println(&jvm::string_of(&sum).concat(s.next()?));
            s.next_int()?;
        }
        "two scanners" => {
            out_println(&Scanner::new(input()).next_line()?);
            out_println(&Scanner::new(input()).next_line()?);
        }
        "closed" => {
            let s = Scanner::new(input());
            out_println(&s.next_line()?);
            s.close();
            jvm::system::out().close();
            out_println("no");
            err_println(&Scanner::new(input()).has_next_line());
            input().read()?;
        }
        _ => unreachable!("{name}"),
    }
    Ok(())
}

/// The real `System.in` and `System.out`: the test runs itself again for
/// each program, with a file as its input.
#[test]
fn programs_of_their_own_match_the_jdk() {
    let variable = "RUSTPORT_TEST_JVM_IO";
    if let Some(name) = std::env::var_os(variable) {
        print!("<<<");
        std::io::stdout().flush().unwrap();
        jvm::run_main(|| program(name.to_str().unwrap()));
        println!(">>>");
        return;
    }
    let many = "line of input\n".repeat(1000);
    let inputs = [
        "",
        "",
        "",
        "",
        "Ann\n",
        "\u{AC00}\u{B098}\n\u{1F600}\nb\u{FF}d\n",
        "1 2\n3 x y",
        "",
        "one\ntwo\n",
        &many,
        "one\ntwo\n",
    ];
    assert_eq!(inputs.len(), REAL_CASES.len());
    let mut fails = Fails::default();
    for ((name, want), input) in REAL_CASES.iter().zip(inputs) {
        // U+00FF stands for a byte that is not UTF-8.
        let mut parts = input.split('\u{FF}').map(str::as_bytes);
        let mut bytes = parts.next().unwrap_or_default().to_vec();
        for part in parts {
            bytes.push(0xFF);
            bytes.extend_from_slice(part);
        }
        let got = run_again(&[(variable, name)], &bytes, &std::env::temp_dir());
        fails.check(name, &got, want);
    }
    fails.report();
}

/// A folder that no one else has made or can write in, for as long as this
/// value is there.
pub(super) struct NewFolder(pub(super) PathBuf);

impl NewFolder {
    pub(super) fn new(name: &str) -> NewFolder {
        let folder = std::env::temp_dir().canonicalize().unwrap();
        for i in 0.. {
            let name = format!("rustport-jvm-{name}-{}-{i}", std::process::id());
            let folder = folder.join(name);
            match own_folder(&folder) {
                Ok(()) => return NewFolder(folder),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("{}: {e}", folder.display()),
            }
        }
        unreachable!()
    }
}

/// Makes a folder for this account only.
pub(super) fn own_folder(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(folder)
}

impl Drop for NewFolder {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs this test again with these variables in this folder: what it writes
/// between the marks, and how it ends.
pub(super) fn run_again(variables: &[(&str, &str)], input: &[u8], folder: &Path) -> String {
    let test = std::thread::current();
    let test = test.name().unwrap();
    let own = NewFolder::new("input");
    let file = own.0.join("input");
    let mut new = std::fs::File::create_new(&file).unwrap();
    new.write_all(input).unwrap();
    let variable = |(name, value): &(&str, &str)| (name.into(), value.into());
    let run = crate::exec::run(&crate::exec::Spec {
        argv: vec![
            std::env::current_exe().unwrap().into(),
            "--exact".into(),
            "--nocapture".into(),
            test.into(),
        ],
        cwd: folder.into(),
        env: crate::exec::Env::Clean(variables.iter().map(variable).collect()),
        stdin: crate::exec::Stdin::File(file),
        timeout: std::time::Duration::from_secs(60),
        output_cap: 64 * 1024,
        limits: None,
        confine: None,
    });
    let run = run.unwrap();
    // The test harness writes around it.
    let out = String::from_utf8(run.stdout).unwrap();
    let (_, out) = out.split_once("<<<").unwrap();
    let out = out.split_once(">>>").map_or(out, |(out, _)| out);
    let err = String::from_utf8(run.stderr).unwrap();
    format!("{out}|{err}|{}", run.status.code().unwrap())
}
