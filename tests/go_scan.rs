//! Issue #312: `fmt.Scan`, `Scanln`, `Scanf` and their `Fscan` and `Sscan`
//! forms. A Go driver is recorded with Go 1.27.5 and the same driver on the
//! runtime is compared with it case by case: how many values were read, the
//! error text, every value (one that is not read keeps what it had) and what
//! is left to read, on `os.Stdin`, a `bufio.Reader`, a `bufio.Scanner` that
//! takes turns with them, and strings. The inputs are made from pieces that
//! matter to the scanner by a generator with a fixed seed.
//!
//! Needs Go (CI has it).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{parse_report, rustport, shared_target, stderr_text, stdout_text, write};
use serde_json::Value;

/// `<op>[:<types>[:<format in hex>]]` for each argument. `table` reads rows
/// `<op> <types> <most bytes per Read> <format in hex> <text in hex>`.
const GO_MAIN: &str = r#"package main

import (
	"bufio"
	"encoding/hex"
	"fmt"
	"io"
	"os"
	"strconv"
	"strings"
	"unicode/utf8"
)

type level int

type chunks struct {
	b []byte
	n int
}

func (c *chunks) Read(p []byte) (int, error) {
	n := min(len(p), c.n, len(c.b))
	if n == 0 {
		return 0, io.EOF
	}
	copy(p, c.b[:n])
	c.b = c.b[n:]
	return n, nil
}

func targets(types string) []any {
	var out []any
	for _, t := range types {
		switch t {
		case 'i':
			v := 7
			out = append(out, &v)
		case 'h':
			v := int8(7)
			out = append(out, &v)
		case 'u':
			v := uint16(7)
			out = append(out, &v)
		case 'w':
			v := uint64(7)
			out = append(out, &v)
		case 'r':
			v := rune(7)
			out = append(out, &v)
		case 'b':
			v := byte(7)
			out = append(out, &v)
		case 'l':
			v := level(7)
			out = append(out, &v)
		case 'f':
			v := 0.5
			out = append(out, &v)
		case 'g':
			v := float32(0.5)
			out = append(out, &v)
		case 's':
			v := "old"
			out = append(out, &v)
		case 'y':
			v := []byte("old")
			out = append(out, &v)
		case 't':
			v := true
			out = append(out, &v)
		}
	}
	return out
}

// text: the runtime's String holds no bytes that are not UTF-8.
func text(s string) string {
	if !utf8.ValidString(s) || strings.ContainsRune(s, utf8.RuneError) {
		return "invalid"
	}
	return fmt.Sprintf("%q", s)
}

func show(n int, err error, vals []any) string {
	out := fmt.Sprintf("%d %q", n, fmt.Sprint(err))
	for _, v := range vals {
		switch v := v.(type) {
		case *int:
			out += fmt.Sprintf(" %d", *v)
		case *int8:
			out += fmt.Sprintf(" %d", *v)
		case *uint16:
			out += fmt.Sprintf(" %d", *v)
		case *uint64:
			out += fmt.Sprintf(" %d", *v)
		case *rune:
			out += fmt.Sprintf(" %d", *v)
		case *byte:
			out += fmt.Sprintf(" %d", *v)
		case *level:
			out += fmt.Sprintf(" %d", *v)
		case *float64:
			out += fmt.Sprintf(" %v", *v)
		case *float32:
			out += fmt.Sprintf(" %v", *v)
		case *string:
			out += " " + text(*v)
		case *[]byte:
			out += fmt.Sprintf(" [%x]", *v)
		case *bool:
			out += fmt.Sprintf(" %t", *v)
		}
	}
	return out
}

func unhex(s string) string {
	b, _ := hex.DecodeString(s)
	return string(b)
}

func fscan(op string, r io.Reader, format string, vals []any) string {
	var n int
	var err error
	switch {
	case strings.HasSuffix(op, "ln"):
		n, err = fmt.Fscanln(r, vals...)
	case strings.HasSuffix(op, "f"):
		n, err = fmt.Fscanf(r, format, vals...)
	default:
		n, err = fmt.Fscan(r, vals...)
	}
	return show(n, err, vals)
}

func stdin(op, format string, vals []any) string {
	var n int
	var err error
	switch op {
	case "scanln":
		n, err = fmt.Scanln(vals...)
	case "scanf":
		n, err = fmt.Scanf(format, vals...)
	default:
		n, err = fmt.Scan(vals...)
	}
	return show(n, err, vals)
}

func sscan(op, input, format string, vals []any) string {
	var n int
	var err error
	switch op {
	case "scanln":
		n, err = fmt.Sscanln(input, vals...)
	case "scanf":
		n, err = fmt.Sscanf(input, format, vals...)
	default:
		n, err = fmt.Sscan(input, vals...)
	}
	return show(n, err, vals)
}

func table() {
	rows := bufio.NewScanner(os.Stdin)
	for i := 0; rows.Scan(); i++ {
		row := strings.Split(rows.Text(), " ")
		op, format, input := row[0], unhex(row[3]), unhex(row[4])
		if utf8.ValidString(input) {
			fmt.Printf("%d s %s\n", i, sscan(op, input, format, targets(row[1])))
		}
		most, _ := strconv.Atoi(row[2])
		r := bufio.NewReader(&chunks{[]byte(input), most})
		first := fscan(op, r, format, targets(row[1]))
		again := fscan(op, r, format, targets(row[1]))
		left, _ := io.ReadAll(r)
		fmt.Printf("%d f %s | %s | %x\n", i, first, again, left)
	}
}

func main() {
	in := bufio.NewReader(os.Stdin)
	lines := bufio.NewScanner(os.Stdin)
	for _, arg := range os.Args[1:] {
		op := append(strings.Split(arg, ":"), "", "")
		switch op[0] {
		case "table":
			table()
		case "line":
			s, err := in.ReadString('\n')
			fmt.Printf("line %s %v\n", text(s), err)
		case "token":
			ok := lines.Scan()
			fmt.Printf("token %t %s\n", ok, text(lines.Text()))
		case "fresh":
			n, _ := strconv.Atoi(op[1])
			sc := bufio.NewScanner(os.Stdin)
			for range n {
				sc.Scan()
			}
			fmt.Printf("fresh %s\n", text(sc.Text()))
		case "rest":
			b, err := io.ReadAll(os.Stdin)
			fmt.Printf("rest %x %v\n", b, err)
		case "fscan", "fscanln", "fscanf":
			fmt.Printf("%s %s\n", op[0], fscan(op[0], in, unhex(op[2]), targets(op[1])))
		default:
			fmt.Printf("%s %s\n", op[0], stdin(op[0], unhex(op[2]), targets(op[1])))
		}
	}
}
"#;

const RUST_MAIN: &str = r#"use crate::go;
use go::scan::{Source, Target};

struct Chunks {
    bytes: Vec<u8>,
    at: usize,
    most: usize,
}

impl go::io::Reader for Chunks {
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<go::Error>) {
        let n = p.len().min(self.most).min(self.bytes.len() - self.at);
        if n == 0 {
            return (0, Some(go::io::eof()));
        }
        p[..n].copy_from_slice(&self.bytes[self.at..self.at + n]);
        self.at += n;
        (n, None)
    }
}

enum Val {
    Int(i64),
    Small(i8),
    Short(u16),
    Wide(u64),
    Rune(i32),
    Byte(u8),
    Level(go::Ptr<i64>),
    Double(f64),
    Single(f32),
    Text(String),
    Bytes(Vec<u8>),
    Flag(bool),
}

impl Val {
    fn new(kind: char) -> Val {
        match kind {
            'i' => Val::Int(7),
            'h' => Val::Small(7),
            'u' => Val::Short(7),
            'w' => Val::Wide(7),
            'r' => Val::Rune(7),
            'b' => Val::Byte(7),
            'l' => Val::Level(go::Ptr::new(7)),
            'f' => Val::Double(0.5),
            'g' => Val::Single(0.5),
            's' => Val::Text("old".to_string()),
            'y' => Val::Bytes(b"old".to_vec()),
            _ => Val::Flag(true),
        }
    }

    fn target(&mut self) -> &mut dyn Target {
        match self {
            Val::Int(v) => v,
            Val::Small(v) => v,
            Val::Short(v) => v,
            Val::Wide(v) => v,
            Val::Rune(v) => v,
            Val::Byte(v) => v,
            Val::Level(v) => v,
            Val::Double(v) => v,
            Val::Single(v) => v,
            Val::Text(v) => v,
            Val::Bytes(v) => v,
            Val::Flag(v) => v,
        }
    }

    fn show(&self) -> String {
        match self {
            Val::Int(v) => v.to_string(),
            Val::Small(v) => v.to_string(),
            Val::Short(v) => v.to_string(),
            Val::Wide(v) => v.to_string(),
            Val::Rune(v) => v.to_string(),
            Val::Byte(v) => v.to_string(),
            Val::Level(v) => v.get().to_string(),
            Val::Double(v) => go::sprintf!("%v", *v),
            Val::Single(v) => go::sprintf!("%v", *v),
            Val::Text(v) => text(v),
            Val::Bytes(v) => format!("[{}]", hex(v)),
            Val::Flag(v) => v.to_string(),
        }
    }
}

fn text(s: &str) -> String {
    if s.contains('\u{FFFD}') {
        return "invalid".to_string();
    }
    go::strconv::quote(s)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0))
        .collect()
}

fn unhex_text(s: &str) -> String {
    String::from_utf8(unhex(s)).unwrap_or_default()
}

fn nil_or(err: &Option<go::Error>) -> String {
    match err {
        Some(e) => e.to_string(),
        None => "<nil>".to_string(),
    }
}

/// Reads the values `types` names with `call` and shows what came of it.
fn read(
    types: &str,
    call: impl FnOnce(&mut [&mut dyn Target]) -> (usize, Option<go::Error>),
) -> String {
    let mut vals: Vec<Val> = types.chars().map(Val::new).collect();
    let (n, err) = {
        let mut targets: Vec<&mut dyn Target> = vals.iter_mut().map(Val::target).collect();
        call(&mut targets)
    };
    let mut out = format!("{n} {}", go::strconv::quote(&nil_or(&err)));
    for v in &vals {
        out.push(' ');
        out.push_str(&v.show());
    }
    out
}

fn fscan<S: Source>(op: &str, r: &mut S, format: &str, types: &str) -> String {
    read(types, |targets| {
        if op.ends_with("ln") {
            go::fmt::fscanln(r, targets)
        } else if op.ends_with('f') {
            go::fmt::fscanf(r, format, targets)
        } else {
            go::fmt::fscan(r, targets)
        }
    })
}

fn sscan(op: &str, input: &str, format: &str, types: &str) -> String {
    read(types, |targets| match op {
        "scanln" => go::fmt::sscanln(input, targets),
        "scanf" => go::fmt::sscanf(input, format, targets),
        _ => go::fmt::sscan(input, targets),
    })
}

fn table() {
    let mut rows = go::bufio::new_scanner(go::os::stdin());
    let mut i = 0;
    while rows.scan() {
        let line = rows.text();
        let row: Vec<&str> = line.split(' ').collect();
        let (op, types, format, input) = (row[0], row[1], unhex_text(row[3]), unhex(row[4]));
        if let Ok(input) = std::str::from_utf8(&input) {
            go::printf!("%d s %s\n", i, sscan(op, input, &format, types));
        }
        let mut r = go::bufio::new_reader(Chunks {
            bytes: input,
            at: 0,
            most: row[2].parse().unwrap_or(1),
        });
        let first = fscan(op, &mut r, &format, types);
        let again = fscan(op, &mut r, &format, types);
        let left = go::io::read_all(&mut r).unwrap_or_default();
        go::printf!("%d f %s | %s | %s\n", i, first, again, hex(&left));
        i += 1;
    }
}

pub fn main() {
    let mut buffered = go::bufio::new_reader(go::os::stdin());
    let mut lines = go::bufio::new_scanner(go::os::stdin());
    for arg in go::os::args().iter().skip(1) {
        let mut op: Vec<&str> = arg.split(':').collect();
        op.resize(3, "");
        match op[0] {
            "table" => table(),
            "line" => {
                let (s, err) = buffered.read_string(b'\n');
                go::printf!("line %s %s\n", text(&s), nil_or(&err));
            }
            "token" => {
                let ok = lines.scan();
                go::printf!("token %t %s\n", ok, text(&lines.text()));
            }
            "fresh" => {
                let mut sc = go::bufio::new_scanner(go::os::stdin());
                for _ in 0..op[1].parse::<usize>().unwrap_or(0) {
                    sc.scan();
                }
                go::printf!("fresh %s\n", text(&sc.text()));
            }
            "rest" => {
                let left = go::io::read_all(&mut go::os::stdin()).unwrap_or_default();
                go::printf!("rest %s <nil>\n", hex(&left));
            }
            "fscan" | "fscanln" | "fscanf" => {
                let got = fscan(op[0], &mut buffered, &unhex_text(op[2]), op[1]);
                go::printf!("%s %s\n", op[0], got);
            }
            _ => {
                let got = fscan(op[0], &mut go::os::stdin(), &unhex_text(op[2]), op[1]);
                go::printf!("%s %s\n", op[0], got);
            }
        }
    }
}
"#;

/// Numbers from a fixed seed (xorshift).
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }

    fn pick<'a, T: ?Sized>(&mut self, from: &[&'a T]) -> &'a T {
        from[self.below(from.len())]
    }
}

const TYPES: &str = "ihuwrblfgsyt";

/// What a value of each kind may look like, wrong ones too.
const INTS: &[&[u8]] = &[
    b"0",
    b"7",
    b"-3",
    b"+12",
    b"42",
    b"007",
    b"0x1F",
    b"0b101",
    b"0o17",
    b"0x",
    b"1_000",
    b"_1",
    b"1__0",
    b"127",
    b"128",
    b"-128",
    b"-129",
    b"255",
    b"300",
    b"65535",
    b"65536",
    b"2147483648",
    b"9223372036854775807",
    b"-9223372036854775808",
    b"9223372036854775808",
    b"18446744073709551615",
    b"99999999999999999999",
    b"U+1F600",
    b"U1F",
    b"1F",
    b"17",
    b"101",
    b"12,",
    b"5%",
    b"-",
    b"3.7",
];
const FLOATS: &[&[u8]] = &[
    b"1.5",
    b"-2.5e3",
    b".5",
    b"5.",
    b"1e",
    b"1e400",
    b"1e39",
    b"-1e-400",
    b"0.1",
    b"16777217",
    b"1.5p3",
    b"-1p-1080",
    b"5e-324p1",
    b"1p2000",
    b"1p+",
    b"1.2.3p4",
    b"0x1p-2",
    b"0x1.8",
    b"1_0.5",
    b"NaN",
    b"nax",
    b"inf",
    b"-Inf",
    b"infinity",
    b"+",
    b"-0",
];
const BOOLS: &[&[u8]] = &[
    b"true", b"TRUE", b"tru", b"t", b"T", b"1", b"0", b"F", b"false", b"fals", b"falsey", b"yes",
];
const WORDS: &[&[u8]] = &[
    b"abc",
    b"a,b",
    b"h\xc3\xa9llo",
    b"\xe4\xb8\x96\xe7\x95\x8c",
    b"\"a b\\n\"",
    b"\"a\\q\"",
    b"\"a\\\"b\"",
    b"\"open",
    b"`raw x`",
    b"`open",
    b"'x'",
    b"4a4b",
    b"4a4",
    b"4ag",
    b"%",
    b"x",
    b"\xff",
    b"\xe4\xb8",
    b"a\xc3(",
    b"\xf0\x9f\x98",
    b"\xef\xbf\xbd",
];

const BETWEEN: &[&[u8]] = &[
    b" ",
    b" ",
    b" ",
    b" ",
    b" ",
    b" ",
    b" ",
    b"  ",
    b"\t",
    b"\n",
    b"\n",
    b"\r\n",
    b"\r",
    b"\r ",
    b"\n\n",
    b" \n ",
    b"\x0b",
    b"",
    b",",
    b"-",
    b":",
    b"\xc2\xa0",
    b"\xe2\x80\xa8",
    b"\xe3\x80\x80",
];

const FORMATS: &[&str] = &[
    "%d",
    "%d",
    "%5d",
    "%2d",
    "%1d",
    "%0d",
    "%x",
    "%X",
    "%o",
    "%b",
    "%c",
    "%c",
    "%3c",
    "%U",
    "%v",
    "%v",
    "%s",
    "%s",
    "%3s",
    "%10s",
    "%1s",
    "%q",
    "%f",
    "%g",
    "%e",
    "%4f",
    "%t",
    "%%",
    "%z",
    "% d",
    "%-5d",
    "%1234567890d",
    " ",
    " ",
    "  ",
    "\n",
    " \n",
    "\n ",
    "\n\n",
    "\t",
    "\r\n",
    ",",
    "-",
    ":",
    "a",
    "abc",
    "é",
    "世",
    "%",
    "%é",
    "x",
];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Values for `types`, most of them of the kind that is asked for, and more
/// after them.
fn input(random: &mut Random, types: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if random.below(8) == 0 {
        out.extend_from_slice(random.pick(BETWEEN));
    }
    let more = random.below(3);
    for t in types.chars().chain(std::iter::repeat_n('?', more)) {
        let of = match (random.below(8), t) {
            (0, _) | (_, '?') => [INTS, FLOATS, BOOLS, WORDS][random.below(4)],
            (_, 'f' | 'g') => FLOATS,
            (_, 's' | 'y') => WORDS,
            (_, 't') => BOOLS,
            _ => INTS,
        };
        out.extend_from_slice(random.pick(of));
        out.extend_from_slice(random.pick(BETWEEN));
    }
    if random.below(4) == 0 {
        out.pop();
    }
    out
}

fn types(random: &mut Random, most: usize) -> String {
    let all: Vec<char> = TYPES.chars().collect();
    (0..random.below(most + 1))
        .map(|_| all[random.below(all.len())])
        .collect()
}

/// A format for `types`: mostly a verb for each that reads it, and what is
/// between them.
fn format(random: &mut Random, types: &str) -> String {
    let mut out = String::new();
    for (i, t) in types.chars().enumerate() {
        match random.below(6) {
            0 => out.push_str(random.pick(FORMATS)),
            1..=3 if i > 0 => out.push(' '),
            _ => {}
        }
        out.push_str(match (random.below(8), t) {
            (0, _) => random.pick(FORMATS),
            (1 | 2, _) => "%v",
            (_, 'f' | 'g') => random.pick(&["%f", "%g", "%e", "%5f"]),
            (_, 's' | 'y') => random.pick(&["%s", "%s", "%q", "%x", "%4s"]),
            (_, 't') => "%t",
            _ => random.pick(&["%d", "%d", "%d", "%3d", "%x", "%o", "%b", "%c", "%U"]),
        });
    }
    if random.below(6) == 0 {
        out.push_str(random.pick(FORMATS));
    }
    out
}

fn rows() -> String {
    let mut random = Random(312);
    let mut out = String::new();
    for _ in 0..6000 {
        let op = random.pick(&["scan", "scanln", "scanf", "scanf"]);
        let types = types(&mut random, 3);
        let format = format(&mut random, &types);
        let most = [1, 2, 3, 4096][random.below(4)];
        let text = input(&mut random, &types);
        out.push_str(&format!(
            "{op} {types} {most} {} {}\n",
            hex(format.as_bytes()),
            hex(&text)
        ));
    }
    out
}

/// What Go prints for some of the named cases.
const GO_SAYS: &[(&str, &str)] = &[
    (
        "guess",
        "scanln 0 \"expected integer\" 7\nscanln 0 \"expected integer\" 7\nscanln 0 \"expected integer\" 7\nscanln 0 \"unexpected newline\" 7\nscanln 1 \"expected newline\" 5\nscanln 0 \"unexpected newline\" 7\nscanln 0 \"unexpected newline\" 7\n",
    ),
    (
        "too-far",
        "scan 1 \"<nil>\" 5\nscan 1 \"<nil>\" 6\nscan 1 \"<nil>\" \"abc\"\nrest 646566 <nil>\n",
    ),
    (
        "put-back",
        "fscan 1 \"<nil>\" 5\nfscanf 1 \"<nil>\" 6\nline \" abc\\n\" <nil>\nfscan 1 \"<nil>\" \"def\"\nline \"\\n\" <nil>\n",
    ),
    (
        "scanner-first",
        "token true \"one\"\nscan 0 \"EOF\" \"old\"\ntoken true \"two\"\ntoken false \"\"\n",
    ),
    (
        "past-8k",
        "fresh \"line 999\"\nscanln 1 \"unexpected newline\" \"1339\" \"old\"\nfresh \"line 1539\"\nscan 1 \"expected integer\" \"749\" 7\n",
    ),
    (
        "empty",
        "scan 0 \"EOF\" 7\nscanln 0 \"<nil>\"\nscanf 0 \"EOF\" 7\n",
    ),
];

const ERRORS: &[&str] = &[
    "\"expected integer\"",
    "\"expected newline\"",
    "\"unexpected newline\"",
    "\"EOF\"",
    "\"unexpected EOF\"",
    "\"strconv.ParseInt: parsing ",
    "\"strconv.ParseUint: parsing ",
    "\"strconv.ParseFloat: parsing ",
    "\"strconv.Atoi: parsing ",
    "\"integer overflow on token ",
    "\"unsigned integer overflow on token ",
    "\"syntax error scanning boolean\"",
    "\"bad unicode format \"",
    "\"expected quoted string\"",
    "\"no hex data for %x string\"",
    "\"bad verb '%",
    "\"missing literal %\"",
    "\"too few operands for format '%",
    "\"input does not match format\"",
    "\"expected space in input to match format\"",
    "\"newline in format does not match input\"",
    "\"newline in input does not match format\"",
];

/// (case, args, stdin): the named shapes, then random turns on `os.Stdin`.
fn cases() -> Vec<(String, Vec<String>, Vec<u8>)> {
    let long: String = (0..3000).map(|i| format!("line {i}\n")).collect();
    let mut out: Vec<(String, Vec<String>, Vec<u8>)> = [
        ("table", vec!["table"], rows().into_bytes()),
        (
            // A guessing game: what a wrong line leaves is read next.
            "guess",
            vec!["scanln:i"; 7],
            b"abc\n5 6\n\n 7 \n8\r\n9".to_vec(),
        ),
        (
            // The character read too far is lost on os.Stdin.
            "too-far",
            vec!["scan:i", "scan:i", "scan:s", "rest"],
            b"5,6 abc\ndef".to_vec(),
        ),
        (
            "put-back",
            vec!["fscan:i", "fscanf:i:2c2564", "line", "fscan:s", "line"],
            b"5,6 abc\ndef\nlast".to_vec(),
        ),
        (
            // The scanner has read it all by the time fmt.Scan asks.
            "scanner-first",
            vec!["token", "scan:s", "token", "token"],
            b"one\ntwo\n".to_vec(),
        ),
        (
            "scan-first",
            vec!["scan:s", "token", "token", "token"],
            b"one\ntwo\nthree".to_vec(),
        ),
        (
            // Scanners in turn: what each has buffered is lost with it. Std's
            // own 8 KiB buffer under os.Stdin gave other lines here.
            "past-8k",
            vec!["fresh:1000", "scanln:ss", "fresh:200", "scan:si"],
            long.clone().into_bytes(),
        ),
        (
            "wide-then-rest",
            vec!["fresh:1400", "rest"],
            long.into_bytes(),
        ),
        ("empty", vec!["scan:i", "scanln:", "scanf:i:2564"], vec![]),
    ]
    .into_iter()
    .map(|(name, args, stdin)| {
        let args = args.into_iter().map(str::to_string).collect();
        (name.to_string(), args, stdin)
    })
    .collect();
    let mut random = Random(20261224);
    for i in 0..40 {
        let mut args = Vec::new();
        let mut stdin = Vec::new();
        for _ in 0..2 + random.below(6) {
            let op = random.pick(&[
                "scan", "scan", "scanln", "scanln", "scanf", "fscan", "fscanln", "fscanf", "line",
                "token",
            ]);
            if matches!(op, "line" | "token") {
                args.push(op.to_string());
                stdin.extend(input(&mut random, "s"));
                continue;
            }
            let types = types(&mut random, 2);
            let format = format(&mut random, &types);
            args.push(format!("{op}:{types}:{}", hex(format.as_bytes())));
            stdin.extend(input(&mut random, &types));
        }
        args.push("rest".to_string());
        out.push((format!("random-{i:02}"), args, stdin));
    }
    out
}

fn sample(root: &Path) -> PathBuf {
    let sample = root.join("scans");
    write(
        &sample.join("sample.toml"),
        "name = \"scans\"\nlang = \"go\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"go\", \"-C\", \"{src}\", \"build\", \"-trimpath\", \"-o\", \"{bin}\", \".\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"scans\"\n",
    );
    write(&sample.join("src/go.mod"), "module scans\n\ngo 1.27\n");
    write(&sample.join("src/main.go"), GO_MAIN);
    for (case, args, stdin) in cases() {
        let dir = sample.join("cases").join(case);
        let args: Vec<String> = args.iter().map(|a| format!("{a:?}")).collect();
        write(
            &dir.join("case.toml"),
            &format!("args = [{}]\nstdin = \"stdin.txt\"\n", args.join(", ")),
        );
        fs::write(dir.join("stdin.txt"), stdin).unwrap();
    }
    sample
}

fn recorded(sample: &Path, case: &str) -> String {
    fs::read_to_string(sample.join("cases").join(case).join("expected/stdout")).unwrap()
}

#[test]
fn scanning_matches_go() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = sample(tmp.path());
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );

    // What Go 1.27.5 did, as recorded.
    for (case, stdout) in GO_SAYS {
        assert_eq!(recorded(&sample, case), *stdout, "{case}");
    }
    // The rows reach these errors.
    let table = recorded(&sample, "table");
    for error in ERRORS {
        assert!(table.contains(error), "{error}");
    }

    let input = rustport::convert::read_input(&sample, None).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let rendered = skeleton.render(&rustport::skeleton::Filled::default());
    let krate = tmp.path().join("scans-rs");
    for (path, text) in &rendered.files {
        write(&krate.join(path), text);
    }
    write(&krate.join("src/main_go.rs"), RUST_MAIN);
    let json = rustport()
        .arg("compare")
        .arg(&sample)
        .arg("--rust")
        .arg(&krate)
        .arg("--json")
        .arg("--target-dir")
        .arg(shared_target("go-scan"))
        .output()
        .unwrap();
    let report = parse_report(&json);
    let compared = report["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", stderr_text(&json)));
    assert_eq!(compared.len(), cases().len());
    for case in compared {
        assert_eq!(
            case["mismatches"],
            Value::Array(Vec::new()),
            "{}",
            case["name"]
        );
    }
    assert_eq!(json.status.code(), Some(0), "{}", stderr_text(&json));
}
