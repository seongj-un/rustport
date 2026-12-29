//! The Go runtime against Go 1.27.5: every expected value comes from
//! `expected.rs`, which `go_expected.go` wrote with the stage's Go (run it
//! again after changing an input there). Each test lists every mismatch at
//! once.

#![allow(
    clippy::approx_constant,
    clippy::excessive_precision,
    clippy::type_complexity
)]

use std::cell::RefCell;
use std::rc::Rc;

use super::runtime_go_tests as go;
use go::fmt::V;
use go::io::{Reader as _, Writer as _};
use go::v;

/// A Go value of the tables, built into a [`V`] by [`to_v`].
#[derive(Debug, Clone, Copy)]
pub enum A {
    I(i64, &'static str),
    U(u64, &'static str),
    F(f64, &'static str),
    S(&'static str),
    B(bool),
    Bytes(&'static [u8]),
    Err(&'static str),
    Nil,
    NilOf(&'static str),
    Slice(&'static str, &'static [A]),
    Map(&'static str, &'static [(A, A)]),
    Struct(&'static str, &'static [(&'static str, A)]),
    Ptr(&'static A),
    Stringer(&'static str, &'static str, &'static A),
    Named(&'static str, &'static A),
}

include!("expected.rs");

fn to_v(a: &A) -> V {
    match *a {
        A::I(i, t) => V::Int(i, t.into()),
        A::U(u, t) => V::Uint(u, t.into()),
        A::F(f, t) => V::Float(f, t.into()),
        A::S(s) => V::Str(s.into()),
        A::B(b) => V::Bool(b),
        A::Bytes(b) => go::fmt::bytes(b),
        A::Err(m) => V::Error(go::errors::new(m)),
        A::Nil => V::Nil(String::new()),
        A::NilOf(t) => V::Nil(t.into()),
        A::Slice(t, xs) => V::Slice(t.into(), xs.iter().map(to_v).collect()),
        A::Map(t, kv) => V::Map(
            t.into(),
            kv.iter().map(|(k, x)| (to_v(k), to_v(x))).collect(),
        ),
        A::Struct(t, fields) => V::Struct(
            t.into(),
            fields
                .iter()
                .map(|(n, x)| (n.to_string(), to_v(x)))
                .collect(),
        ),
        A::Ptr(x) => V::Ptr(Box::new(to_v(x))),
        A::Stringer(t, s, x) => V::stringer(t, s.into(), to_v(x)),
        A::Named(t, x) => V::named(t, to_v(x)),
    }
}

#[derive(Default)]
struct Fails(Vec<String>);

impl Fails {
    fn check(&mut self, what: impl std::fmt::Debug, got: &str, want: &str) {
        if got != want {
            self.0
                .push(format!("{what:?}\n   got: {got:?}\n  want: {want:?}"));
        }
    }

    fn report(self) {
        assert!(
            self.0.is_empty(),
            "{} mismatches:\n{}",
            self.0.len(),
            self.0.join("\n")
        );
    }
}

fn err_text(e: &Option<go::Error>) -> String {
    e.as_ref().map(go::Error::error).unwrap_or_default()
}

fn nil_or(r: Result<(), go::Error>) -> String {
    match r {
        Ok(()) => "<nil>".into(),
        Err(e) => e.error(),
    }
}

#[test]
fn fmt_matches_go() {
    let mut fails = Fails::default();
    for (format, args, want) in FORMATS {
        let vs: Vec<V> = args.iter().map(to_v).collect();
        fails.check((format, args), &go::fmt::sprintf(format, &vs), want);
    }
    for (args, sprint, sprintln) in PRINTS {
        let vs: Vec<V> = args.iter().map(to_v).collect();
        fails.check(("Sprint", args), &go::fmt::sprint(&vs), sprint);
        fails.check(("Sprintln", args), &go::fmt::sprintln(&vs), sprintln);
    }
    // The macros take Rust values.
    let name = String::from("pen");
    fails.check(
        "sprintf!",
        &go::sprintf!("%-4s|%3d|%.1f|%v|%c", name, 7i64, 2.25f64, true, 'x'),
        "pen |  7|2.2|true|x",
    );
    fails.report();
}

fn res<T: std::fmt::Display>(r: Result<T, go::Error>) -> String {
    match r {
        Ok(v) => format!("ok:{v}"),
        Err(e) => format!("err:{}", e.error()),
    }
}

#[test]
fn strconv_matches_go() {
    use go::strconv as sc;
    let mut fails = Fails::default();
    for (op, a, _b, n, m, want) in CALLS {
        let got = match *op {
            "atoi" => res(sc::atoi(a)),
            "parse_int" => res(sc::parse_int(a, *n, *m)),
            "parse_uint" => res(sc::parse_uint(a, *n, *m)),
            "parse_float" => match sc::parse_float(a, *m) {
                Ok(v) => format!("ok:{}", sc::format_float(v, b'g', -1, 64)),
                Err(e) => format!("err:{}", e.error()),
            },
            "parse_bool" => res(sc::parse_bool(a)),
            "unquote" => res(sc::unquote(a)),
            "quote" => format!(
                "{} {} {}",
                sc::quote(a),
                sc::quote_to_ascii(a),
                sc::can_backquote(a)
            ),
            "format_int" => sc::format_int(a.parse().unwrap(), *n),
            other => panic!("{other}"),
        };
        fails.check((op, a, n, m), &got, want);
    }
    for (value, f, prec, bits, want) in FORMAT_FLOAT {
        let got = sc::format_float(*value, *f, *prec, *bits);
        fails.check((value, *f as char, prec, bits), &got, want);
    }
    for (r, q, qa) in QUOTE_RUNE {
        fails.check(("QuoteRune", r), &sc::quote_rune(*r), q);
        fails.check(("QuoteRuneToASCII", r), &sc::quote_rune_to_ascii(*r), qa);
    }
    fails.report();
}

#[test]
fn strings_match_go() {
    use go::strings as st;
    let q = |x: V| go::fmt::sprintf("%q", &[x]);
    let mut fails = Fails::default();
    for (op, a, b, c, n, want) in STRINGS {
        let got = match *op {
            "split_n" => q(v(&st::split_n(a, b, *n))),
            "split_after" => q(v(&st::split_after(a, b))),
            "fields" => q(v(&st::fields(a))),
            "replace" => q(v(&st::replace(a, b, c, *n))),
            "case" => q(v(&vec![st::to_upper(a), st::to_lower(a)])),
            "trim_space" => q(v(&st::trim_space(a))),
            "equal_fold" => st::equal_fold(a, b).to_string(),
            "index" => format!(
                "{} {} {} {}",
                st::index(a, b),
                st::last_index(a, b),
                st::count(a, b),
                st::contains(a, b)
            ),
            "trim" => q(v(&vec![
                st::trim(a, b),
                st::trim_left(a, b),
                st::trim_right(a, b),
                st::trim_prefix(a, b),
                st::trim_suffix(a, c),
            ])),
            "cut" => {
                let (before, after, found) = st::cut(a, b);
                format!(
                    "{} {} {found}",
                    go::strconv::quote(&before),
                    go::strconv::quote(&after)
                )
            }
            "repeat" => q(v(&st::repeat(a, *n))),
            "join" => q(v(&st::join(&st::split(a, "|"), b))),
            "index_any" => format!("{} {}", st::index_any(a, b), st::contains_any(a, b)),
            "index_rune" => {
                let r = b.chars().next().unwrap() as i32;
                format!(
                    "{} {} {}",
                    st::index_rune(a, r),
                    st::contains_rune(a, r),
                    st::index_byte(a, b.as_bytes()[0])
                )
            }
            "has" => format!("{} {}", st::has_prefix(a, b), st::has_suffix(a, c)),
            "compare" => st::compare(a, b).to_string(),
            "title_map" => q(v(&st::map(
                |r| {
                    if r == 'o' as i32 {
                        -1
                    } else {
                        go::unicode::to_upper(r)
                    }
                },
                a,
            ))),
            other => panic!("{other}"),
        };
        fails.check((op, a, b, c, n), &got, want);
    }
    let mut builder = st::Builder::new();
    builder.write_string("a");
    builder.write_rune(0x263A);
    let _ = builder.write_byte(b'!');
    fails.check("Builder", &builder.string(), "a☺!");
    fails.report();
}

#[test]
fn unicode_and_utf8_match_go() {
    use go::unicode as u;
    let mut fails = Fails::default();
    assert_eq!(go::tables::UNICODE_VERSION, UNICODE_VERSION_GO);
    let classes: [fn(i32) -> bool; 8] = [
        u::is_print,
        u::is_letter,
        u::is_digit,
        u::is_number,
        u::is_punct,
        u::is_upper,
        u::is_lower,
        u::is_space,
    ];
    for (r, bits, upper, lower) in RUNES {
        let got: u32 = classes
            .iter()
            .enumerate()
            .filter(|(_, f)| f(*r))
            .map(|(i, _)| 1 << i)
            .sum();
        fails.check(("classes", r), &got.to_string(), &bits.to_string());
        fails.check(
            ("ToUpper", r),
            &u::to_upper(*r).to_string(),
            &upper.to_string(),
        );
        fails.check(
            ("ToLower", r),
            &u::to_lower(*r).to_string(),
            &lower.to_string(),
        );
    }
    for (bytes, first, last, full, valid, count) in UTF8 {
        let got = format!(
            "{:?} {:?} {} {} {}",
            go::utf8::decode_rune(bytes),
            go::utf8::decode_last_rune(bytes),
            go::utf8::full_rune(bytes),
            go::utf8::valid(bytes),
            go::utf8::rune_count(bytes)
        );
        let want = format!("{first:?} {last:?} {full} {valid} {count}");
        fails.check(bytes, &got, &want);
    }
    for (r, len, valid) in RUNE_LEN {
        let got = format!("{} {}", go::utf8::rune_len(*r), go::utf8::valid_rune(*r));
        fails.check(r, &got, &format!("{len} {valid}"));
    }
    fails.report();
}

/// At most three bytes per `Read`, as the Go side reads.
struct Chunks(Vec<u8>, usize);

impl go::io::Reader for Chunks {
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<go::Error>) {
        if self.1 >= self.0.len() {
            return (0, Some(go::io::eof()));
        }
        let n = p.len().min(3).min(self.0.len() - self.1);
        p[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
        self.1 += n;
        (n, None)
    }
}

fn short(s: &str) -> String {
    if s.len() > 40 {
        format!("<{} bytes>", s.len())
    } else {
        s.to_string()
    }
}

struct Recorder(Rc<RefCell<Vec<usize>>>);

impl go::io::Writer for Recorder {
    fn write(&mut self, p: &[u8]) -> (usize, Option<go::Error>) {
        self.0.borrow_mut().push(p.len());
        (p.len(), None)
    }
}

#[test]
fn bufio_matches_go() {
    use go::bufio;
    let mut fails = Fails::default();
    for (pre, ch, count, post, split, cap, max, tokens, err) in SCAN {
        let mut input = pre.to_vec();
        input.extend(std::iter::repeat_n(*ch, *count));
        input.extend_from_slice(post);
        let mut s = bufio::new_scanner(Chunks(input, 0));
        match split {
            b'w' => s.split(bufio::SCAN_WORDS),
            b'r' => s.split(bufio::SCAN_RUNES),
            _ => {}
        }
        if *max > 0 {
            s.buffer(*cap, *max);
        }
        let mut got = Vec::new();
        while s.scan() {
            got.push(short(&s.text()));
        }
        let what = (pre, *ch as char, count, *split as char);
        fails.check(what, &format!("{got:?}"), &format!("{tokens:?}"));
        fails.check(what, &err_text(&s.err()), err);
    }
    for (writes, flush, chunks) in WRITER {
        let sizes = Rc::new(RefCell::new(Vec::new()));
        let mut w = bufio::new_writer(Recorder(Rc::clone(&sizes)));
        for n in *writes {
            w.write(&vec![0u8; *n]);
        }
        if *flush {
            w.flush().unwrap();
        }
        fails.check(
            (writes, flush),
            &format!("{:?}", sizes.borrow()),
            &format!("{chunks:?}"),
        );
    }
    for (input, zs, delim, parts) in READ_STRING {
        let mut bytes = vec![b'z'; *zs];
        bytes.extend_from_slice(input.as_bytes());
        let mut r = bufio::new_reader(Chunks(bytes, 0));
        let mut got = Vec::new();
        loop {
            let (s, err) = r.read_string(*delim);
            let stop = err.is_some();
            got.push((short(&s), err_text(&err)));
            if stop {
                break;
            }
        }
        let want: Vec<(String, String)> = parts
            .iter()
            .map(|(s, e)| (s.to_string(), e.to_string()))
            .collect();
        fails.check(input, &format!("{got:?}"), &format!("{want:?}"));
    }
    fails.report();
}

/// Issue #77: a float converted to each integer type gives what Go 1.27.5
/// gives on amd64, for an f64 and for an f32 argument.
#[test]
fn float_to_int_matches_go_on_amd64() {
    let mut fails = Fails::default();
    for (x, is_f32, i64_, i32_, i16_, i8_, u64_, u32_, u16_, u8_) in FLOAT_TO_INT {
        let got = if *is_f32 {
            let y = *x as f32;
            assert!(y as f64 == *x || x.is_nan(), "{x:e} is a float32");
            (
                go::float_to_i64(y),
                go::float_to_i32(y),
                go::float_to_i16(y),
                go::float_to_i8(y),
                go::float_to_u64(y),
                go::float_to_u32(y),
                go::float_to_u16(y),
                go::float_to_u8(y),
            )
        } else {
            (
                go::float_to_i64(*x),
                go::float_to_i32(*x),
                go::float_to_i16(*x),
                go::float_to_i8(*x),
                go::float_to_u64(*x),
                go::float_to_u32(*x),
                go::float_to_u16(*x),
                go::float_to_u8(*x),
            )
        };
        let want = (*i64_, *i32_, *i16_, *i8_, *u64_, *u32_, *u16_, *u8_);
        fails.check((x, is_f32), &format!("{got:?}"), &format!("{want:?}"));
    }
    assert!(FLOAT_TO_INT.len() >= 90);
    fails.report();
}

#[test]
fn flag_matches_go() {
    let mut fails = Fails::default();
    for (args, output, err, rest, values) in FLAGS {
        let buf = Rc::new(RefCell::new(go::strings::Builder::new()));
        let mut f = go::flag::new_flag_set("prog");
        f.set_output(Rc::clone(&buf));
        let format = f.string("format", "text", "output `format`: text or csv");
        let n = f.int("n", 10, "number of rows");
        let q = f.bool("q", false, "quiet output");
        let ratio = f.float64("ratio", 0.5, "threshold ratio\nsecond line");
        let label = f.string("label", "", "label");
        let verbose = f.bool("v", true, "verbose");
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let e = match f.parse(&args) {
            Ok(()) => String::new(),
            Err(e) => e.error(),
        };
        fails.check((&args, "output"), &buf.borrow().string(), output);
        fails.check((&args, "error"), &e, err);
        fails.check(
            (&args, "args"),
            &format!("{:?}", f.args()),
            &format!("{rest:?}"),
        );
        let got = go::sprintf!(
            "%s|%d|%t|%g|%s|%t",
            format.get(),
            n.get(),
            q.get(),
            ratio.get(),
            label.get(),
            verbose.get()
        );
        fails.check((&args, "values"), &got, values);
    }
    fails.report();
}

fn compare_pairs(got: Vec<(String, String)>, want: &[(&str, &str)]) {
    let mut fails = Fails::default();
    assert_eq!(got.len(), want.len(), "{got:?}");
    for ((gk, gv), (wk, wv)) in got.iter().zip(want) {
        assert_eq!(gk, wk);
        fails.check(gk, gv, wv);
    }
    fails.report();
}

#[test]
fn errors_match_go() {
    use go::errors;
    let mut kv: Vec<(String, String)> = Vec::new();
    let mut add = |k: &str, x: String| kv.push((k.to_string(), x));
    let base = errors::new("boom");
    let eof = go::io::eof();
    let wrap = go::errorf!("load %s: %w", "a.txt", base);
    add("wrap", wrap.error());
    add("wrap.is.base", errors::is(&wrap, &base).to_string());
    add(
        "wrap.unwrap.is.base",
        errors::unwrap(&wrap).is_some_and(|e| e == base).to_string(),
    );
    add("wrap.type", go::sprintf!("%T", wrap));
    let two = go::errorf!("%w + %w", base, eof);
    add("two", two.error());
    add("two.is.eof", errors::is(&two, &eof).to_string());
    add("two.unwrap.nil", errors::unwrap(&two).is_none().to_string());
    add("two.type", go::sprintf!("%T", two));
    let plain = go::errorf!("plain %v", base);
    add("plain.is.base", errors::is(&plain, &base).to_string());
    add("plain.type", go::sprintf!("%T", plain));
    let nilw = go::fmt::errorf("x %w", &[V::Nil(String::new())]);
    add("nilw", nilw.error());
    add(
        "nilw.unwrap.nil",
        errors::unwrap(&nilw).is_none().to_string(),
    );
    add("sprintf.w", go::sprintf!("%w", base));
    let joined = errors::join(&[Some(base.clone()), None, Some(eof.clone())]).unwrap();
    add("join", joined.error());
    add("join.is.eof", errors::is(&joined, &eof).to_string());
    add(
        "join.nil",
        errors::join(&[None, None]).is_none().to_string(),
    );
    let aerr = go::strconv::atoi("12a").unwrap_err();
    add("atoi", aerr.error());
    add(
        "atoi.is.syntax",
        errors::is(&aerr, &go::strconv::err_syntax()).to_string(),
    );
    add("atoi.type", go::sprintf!("%T", aerr));
    let rerr = go::os::read_file("/nonexistent-rustport/x").unwrap_err();
    add("readfile", rerr.error());
    add(
        "readfile.is.notexist",
        errors::is(&rerr, &go::os::err_not_exist()).to_string(),
    );
    add(
        "readfile.isnotexist",
        go::os::is_not_exist(&rerr).to_string(),
    );
    add("readfile.type", go::sprintf!("%T", rerr));
    let deep = go::errorf!("outer: %w", go::errorf!("mid: %w", base));
    add("deep", deep.error());
    add("deep.is.base", errors::is(&deep, &base).to_string());
    add("new.equal", (errors::new("boom") == base).to_string());
    add("is.self", errors::is(&base, &base).to_string());
    add("eof", eof.error());
    compare_pairs(kv, ERRORS);
}

#[test]
fn os_matches_go() {
    use go::os;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap().to_string();
    let j = |name: &str| format!("{dir}/{name}");
    let mut kv: Vec<(String, String)> = Vec::new();
    let mut add = |k: &str, x: String| kv.push((k.to_string(), x.replace(&dir, "{dir}")));
    add(
        "readfile.missing",
        os::read_file(&j("missing")).unwrap_err().error(),
    );
    add("readfile.dir", os::read_file(&dir).unwrap_err().error());
    add(
        "writefile",
        nil_or(os::rt_write_file(&j("file"), b"data\n", 0o644)),
    );
    add(
        "mkdirall.under.file",
        nil_or(os::rt_mkdir_all(&j("file/sub"), 0o755)),
    );
    add("mkdirall.file", nil_or(os::rt_mkdir_all(&j("file"), 0o755)));
    let e = os::rt_mkdir(&j("file"), 0o755).unwrap_err();
    add("mkdir.exists", e.error());
    add("mkdir.exists.isexist", os::is_exist(&e).to_string());
    add(
        "writefile.nodir",
        nil_or(os::rt_write_file(&j("nodir/x"), b"", 0o644)),
    );
    add("open.missing", os::open(&j("missing")).unwrap_err().error());
    let mut f = os::open(&j("file")).unwrap();
    add("close", nil_or(f.close()));
    add("close.again", nil_or(f.close()));
    add("read.closed", err_text(&f.read(&mut [0u8; 4]).1));
    add(
        "mkdirall.deep",
        nil_or(os::rt_mkdir_all(&j("a/b/c/"), 0o755)),
    );
    add(
        "mkdirall.deep.isdir",
        std::path::Path::new(&j("a/b/c")).is_dir().to_string(),
    );
    let e =
        os::rt_open_file(&j("file"), os::O_WRONLY | os::O_CREATE | os::O_EXCL, 0o600).unwrap_err();
    add("openfile.excl", e.error());
    add("openfile.excl.isexist", os::is_exist(&e).to_string());
    let mut g = os::rt_open_file(&j("file"), os::O_WRONLY | os::O_APPEND, 0).unwrap();
    g.write_string("more\n");
    g.close().unwrap();
    add(
        "append.data",
        String::from_utf8(os::read_file(&j("file")).unwrap()).unwrap(),
    );
    let mut c = os::rt_create(&j("file")).unwrap();
    c.close().unwrap();
    add(
        "create.truncates",
        os::read_file(&j("file")).unwrap().len().to_string(),
    );
    add(
        "readfile.notdir",
        os::read_file(&j("file/x")).unwrap_err().error(),
    );
    let mode = |name: &str| {
        use std::os::unix::fs::PermissionsExt as _;
        match std::fs::metadata(j(name)) {
            Ok(m) => format!("{:o}", m.permissions().mode() & 0o7700),
            Err(e) => e.to_string(),
        }
    };
    let _ = os::rt_write_file(&j("w4755"), b"", 0o4755);
    add("mode.writefile.4755", mode("w4755"));
    let _ = os::rt_write_file(&j("w2755"), b"", 0o2755);
    add("mode.writefile.2755", mode("w2755"));
    let _ = os::rt_write_file(&j("wsetuid"), b"", os::MODE_SETUID | 0o700);
    add("mode.writefile.setuid", mode("wsetuid"));
    let mut h = os::rt_open_file(&j("o4700"), os::O_WRONLY | os::O_CREATE, 0o4700).unwrap();
    h.close().unwrap();
    add("mode.openfile.4700", mode("o4700"));
    let _ = os::rt_mkdir(&j("d1777"), 0o1777);
    add("mode.mkdir.1777", mode("d1777"));
    let _ = os::rt_mkdir(&j("dsticky"), os::MODE_STICKY | 0o700);
    add("mode.mkdir.sticky", mode("dsticky"));
    compare_pairs(kv, OS);
}

/// Go gives the byte 0xff for the first four and `ea 61` for the last, which
/// no `String` is: an error, not another text (issue #166).
#[test]
fn unquoted_text_that_is_not_utf8_is_an_error() {
    for s in [r#""\xff""#, r"'\xff'", r#""\377""#, r"'\377'", r#""\xeaa""#] {
        assert_eq!(res(go::strconv::unquote(s)), "err:invalid syntax", "{s}");
    }
}

/// Issue #103, a known difference (docs/convert-go.md): Go's strings keep
/// bytes that are not UTF-8, the runtime's hold U+FFFD in their place. What
/// stays bytes keeps them. The Go values beside each line are what the original
/// gives.
#[test]
fn text_that_is_not_utf8_is_read_with_replacement_characters() {
    use go::{bufio, utf8};
    let input = || Chunks(b"caf\xe9 3\nbolt\n".to_vec(), 0);
    let mut s = bufio::new_scanner(input());
    assert!(s.scan());
    let line = s.text();
    assert_eq!(line, "caf\u{fffd} 3"); // Go: "caf\xe9 3"
    assert_eq!(line.len(), 8); // Go: 6
    assert!(utf8::valid_string(&line)); // Go: false
    assert_eq!(s.bytes(), b"caf\xe9 3"); // the same in Go
    assert!(!utf8::valid(&s.bytes())); // the same in Go
    assert!(s.scan());
    assert_eq!(s.text(), "bolt"); // the same in Go: only the bad byte changes
    let (line, err) = bufio::new_reader(input()).read_string(b'\n');
    assert_eq!(line, "caf\u{fffd} 3\n"); // Go: "caf\xe9 3\n"
    assert!(err.is_none());
    // Bytes printed as text, and a character cut in its middle: one U+FFFD.
    let shown = |format: &str, b: &[u8]| go::fmt::sprintf(format, &[go::fmt::bytes(b)]);
    assert_eq!(shown("%s", b"caf\xe9"), "caf\u{fffd}"); // Go: "caf\xe9"
    assert_eq!(shown("%q", b"caf\xe9"), "\"caf\u{fffd}\""); // Go: "\"caf\\xe9\""
    assert_eq!(shown("%s", &"가".as_bytes()[..2]), "\u{fffd}"); // Go: "\xea\xb0"
}

/// Issue #103: a variable that is set stays set when its value is not UTF-8
/// (`LookupEnv` said it was not, so a limit it turns on was off). The test
/// runs itself again with the variable, as setting one here would race with
/// the other tests.
#[test]
fn a_variable_that_is_not_utf8_is_still_set() {
    use go::os;
    use std::os::unix::ffi::OsStrExt;
    let key = "RUSTPORT_TEST_NOT_UTF8";
    if std::env::var_os(key).is_some() {
        assert_eq!(os::lookup_env(key).as_deref(), Some("caf\u{fffd}")); // Go: "caf\xe9", true
        assert_eq!(os::getenv(key), "caf\u{fffd}"); // Go: "caf\xe9"
        assert_eq!(os::lookup_env("RUSTPORT_TEST_NOT_SET"), None);
        assert_eq!(os::getenv("RUSTPORT_TEST_NOT_SET"), "");
        return;
    }
    let name = std::thread::current().name().unwrap().to_string();
    let value = std::ffi::OsStr::from_bytes(b"caf\xe9").to_os_string();
    let run = crate::exec::run(&crate::exec::Spec {
        argv: vec![
            std::env::current_exe().unwrap().into(),
            "--exact".into(),
            name.into(),
        ],
        cwd: std::env::temp_dir(),
        env: crate::exec::Env::Clean(vec![(key.into(), value)]),
        stdin: crate::exec::Stdin::Null,
        timeout: std::time::Duration::from_secs(60),
        output_cap: 64 * 1024,
        limits: None,
        confine: None,
    })
    .unwrap();
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && out.contains("1 passed"), "{out}");
}

/// Issue #79: the caps the rules seal are Unix bits (sticky 0o1000, as the
/// recordings), and a mode is compared as the system gets it: Go's
/// `ModeSticky|0o755` is within a 0o1755 cap, a Unix 0o1000 written as a
/// number reaches the system as nothing, and sticky past a cap without it
/// is refused.
#[test]
fn mode_caps_are_unix_bits() {
    use go::os;
    assert!(!os::past_cap(os::MODE_STICKY | 0o755, Some(0o1755)));
    assert!(!os::past_cap(0o1755, Some(0o755)));
    assert!(os::past_cap(os::MODE_STICKY | 0o755, Some(0o755)));
    assert!(os::past_cap(0o777, Some(0o1755)));
    assert!(os::past_cap(os::MODE_SETUID | 0o600, Some(0o2600)));
    assert!(!os::past_cap(os::MODE_SETUID | 0o600, Some(0o4600)));
    assert!(!os::past_cap(0o7777, None));
}

#[test]
fn math_matches_go() {
    use go::math as m;
    let mut fails = Fails::default();
    for (name, x, y, want) in MATH {
        let got = match *name {
            "pow" => m::pow(*x, *y),
            "log10" => m::log10(*x),
            "log2" => m::log2(*x),
            "exp" => m::exp(*x),
            "log" => m::log(*x),
            "sqrt" => m::sqrt(*x),
            "round" => m::round(*x),
            "floor" => m::floor(*x),
            "ceil" => m::ceil(*x),
            "trunc" => m::trunc(*x),
            "mod" => m::mod_(*x, *y),
            "max" => m::max(*x, *y),
            "min" => m::min(*x, *y),
            other => panic!("{other}"),
        };
        let same = got.to_bits() == want.to_bits() || (got.is_nan() && want.is_nan());
        if !same {
            fails.check((name, x, y), &format!("{got:e}"), &format!("{want:e}"));
        }
    }
    fails.report();
}

#[derive(Clone)]
struct Item {
    name: String,
    qty: i64,
}

impl go::Value for Item {
    fn value(&self) -> V {
        V::strukt(
            "main.item",
            vec![("Name", v(&self.name)), ("Qty", v(&self.qty))],
        )
    }
}

fn items(list: &[(&str, i64)]) -> Vec<Item> {
    list.iter()
        .map(|(n, q)| Item {
            name: n.to_string(),
            qty: *q,
        })
        .collect()
}

struct ByQty(Vec<Item>);

impl go::sort::Interface for ByQty {
    fn len(&self) -> i64 {
        self.0.len() as i64
    }
    fn less(&self, i: i64, j: i64) -> bool {
        self.0[i as usize].qty < self.0[j as usize].qty
    }
    fn swap(&mut self, i: i64, j: i64) {
        self.0.swap(i as usize, j as usize);
    }
}

#[test]
fn sorting_matches_go() {
    use go::{cmp, slices, sort};
    let s = |x: V| go::fmt::sprint(&[x]);
    let mut kv: Vec<(String, String)> = Vec::new();
    let mut add = |k: &str, x: String| kv.push((k.to_string(), x));
    let mut fl = vec![3.0, f64::NAN, -1.0, 2.5, f64::NAN, 0.5];
    sort::float64s(&mut fl);
    add("float64s", s(v(&fl)));
    let mut ss: Vec<String> = ["b", "B", "a", "é", "ab", ""]
        .iter()
        .map(|x| x.to_string())
        .collect();
    slices::sort(&mut ss);
    add("slices.sort", go::sprintf!("%q", ss));
    let mut fs2 = vec![2.0, f64::NAN, -3.0];
    slices::sort(&mut fs2);
    add("slices.sort.float", s(v(&fs2)));
    add("slices.max.nan", s(v(&slices::max(&[1.0, f64::NAN, 3.0]))));
    add("slices.min.zero", s(v(&slices::min(&[0.0, -0.0]))));
    add("slices.max.zero", s(v(&slices::max(&[-0.0, 0.0]))));
    add("slices.max.int", s(v(&slices::max(&[3i64, 9, 2]))));
    add("slices.min.str", slices::min(&["b", "a", "c"]).to_string());
    let (i, ok) = slices::binary_search(&[1i64, 3, 5, 7], &5);
    add("bsearch.found", format!("{i} {ok}"));
    let (i, ok) = slices::binary_search(&[1i64, 3, 5, 7], &4);
    add("bsearch.missing", format!("{i} {ok}"));
    let (i, ok) = slices::binary_search(&["a", "c"], &"b");
    add("bsearch.str", format!("{i} {ok}"));
    let (i, ok) = slices::binary_search(&[f64::NAN, 1.0], &f64::NAN);
    add("bsearch.nan", format!("{i} {ok}"));
    add("search.ints", sort::search_ints(&[1, 3, 5], 4).to_string());
    let strs: Vec<String> = ["a", "c", "e"].iter().map(|x| x.to_string()).collect();
    add(
        "search.strings",
        sort::search_strings(&strs, "e").to_string(),
    );
    add("search", sort::search(100, |i| i * i >= 50).to_string());
    let mut people = items(&[("bob", 30), ("al", 25), ("cy", 35), ("di", 25)]);
    sort::slice(&mut people, |a, b| {
        if a.qty != b.qty {
            a.qty < b.qty
        } else {
            a.name < b.name
        }
    });
    add("sort.slice", s(v(&people)));
    let mut st = items(&[("x", 2), ("y", 1), ("z", 2), ("w", 1)]);
    sort::slice_stable(&mut st, |a, b| a.qty < b.qty);
    add("sort.slicestable", s(v(&st)));
    let mut by = ByQty(items(&[("p", 5), ("q", 1), ("r", 3), ("s", 4), ("t", 2)]));
    sort::sort(&mut by);
    add("sort.sort", s(v(&by.0)));
    add("sort.issorted", sort::is_sorted(&by).to_string());
    let mut strs2: Vec<String> = ["pear", "Apple", "apple", "banana"]
        .iter()
        .map(|x| x.to_string())
        .collect();
    sort::strings(&mut strs2);
    add("sort.strings", s(v(&strs2)));
    let mut ints = vec![5i64, -1, 3, 3, 0];
    sort::ints(&mut ints);
    add("sort.ints", s(v(&ints)));
    add("ints.sorted", sort::ints_are_sorted(&ints).to_string());
    add("cmp.nan", cmp::compare(&f64::NAN, &1.0).to_string());
    add("cmp.zero", cmp::compare(&-0.0, &0.0).to_string());
    add("cmp.less.str", cmp::less(&"a", &"b").to_string());
    add(
        "cmp.nan.nan",
        cmp::compare(&f64::NAN, &f64::NAN).to_string(),
    );
    let mut sf = items(&[("b", 1), ("a", 2), ("c", 1)]);
    slices::sort_func(&mut sf, |a, b| {
        let c = cmp::compare(&a.qty, &b.qty);
        if c != 0 {
            c
        } else {
            go::strings::compare(&a.name, &b.name)
        }
    });
    add("slices.sortfunc", s(v(&sf)));
    let ab: Vec<String> = vec!["a".into(), "b".into()];
    add(
        "slices.index",
        slices::index(&ab, &"b".to_string()).to_string(),
    );
    add(
        "slices.contains",
        slices::contains(&[1i64, 2], &3).to_string(),
    );
    let mut rv = vec![1i64, 2, 3];
    slices::reverse(&mut rv);
    add("slices.reverse", s(v(&rv)));
    add(
        "slices.equal.nan",
        slices::equal(&[f64::NAN], &[f64::NAN]).to_string(),
    );
    let m: std::collections::HashMap<String, i64> = [("z", 1), ("a", 2), ("m", 3)]
        .iter()
        .map(|(k, x)| (k.to_string(), *x))
        .collect();
    add(
        "slices.sorted.keys",
        s(v(&slices::sorted(go::maps::keys(&m)))),
    );
    compare_pairs(kv, SORTS);
}
