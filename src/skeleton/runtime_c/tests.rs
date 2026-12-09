//! The C runtime against glibc: every expected value comes from
//! `expected.rs`, which `c_expected.c` wrote when built with the server's
//! gcc and glibc (build and run it again after changing an input there).

// The table holds the exact doubles glibc was given (`%.17g`), and the
// generated `BUFFERING` type is spelled out in place.
#![allow(
    clippy::excessive_precision,
    clippy::approx_constant,
    clippy::type_complexity
)]

use super::runtime_c_tests as c;
use c::Arg;

include!("expected.rs");

#[test]
fn printf_formats_match_glibc() {
    for (fmt, arg, want) in FORMATS {
        let got = c::format(fmt, &[*arg]);
        assert_eq!(
            String::from_utf8_lossy(&got),
            String::from_utf8_lossy(want),
            "{} {arg:?}",
            String::from_utf8_lossy(fmt)
        );
    }
    // snprintf: cut to size - 1 bytes and a NUL; the whole length back.
    let mut buf = [b'#'; 8];
    assert_eq!(c::snprintf(&mut buf, 4, b"%d", &[Arg::Int(123456)]), 6);
    assert_eq!(&buf[..4], b"123\0");
    assert_eq!(
        c::format(
            b"%*d|%-*d|",
            &[Arg::Int(4), Arg::Int(7), Arg::Int(3), Arg::Int(1)]
        ),
        b"   7|1  |"
    );
}

#[test]
fn strtol_strtod_and_atoi_match_glibc() {
    for (s, base, value, read, errno) in STRTOL {
        c::set_errno(0);
        assert_eq!(
            c::strtol(s, *base),
            (*value, *read),
            "{}",
            String::from_utf8_lossy(s)
        );
        assert_eq!(c::errno(), *errno, "{}", String::from_utf8_lossy(s));
    }
    for (s, value, read, errno) in STRTOD {
        c::set_errno(0);
        let (v, n) = c::strtod(s);
        let same = v == *value && v.is_sign_negative() == value.is_sign_negative()
            || v.is_nan() && value.is_nan();
        assert!(same, "{}: {v} {value}", String::from_utf8_lossy(s));
        assert_eq!(n, *read, "{}", String::from_utf8_lossy(s));
        assert_eq!(c::errno(), *errno, "{}", String::from_utf8_lossy(s));
    }
    for (s, value) in ATOI {
        assert_eq!(c::atoi(s), *value, "{}", String::from_utf8_lossy(s));
    }
}

#[test]
fn strerror_and_ctype_match_glibc() {
    for (e, text) in STRERROR {
        assert_eq!(c::strerror(*e), *text, "{e}");
    }
    let tests: [fn(i32) -> bool; 12] = [
        c::isalpha,
        c::isdigit,
        c::isspace,
        c::isupper,
        c::islower,
        c::isalnum,
        c::ispunct,
        c::isprint,
        c::iscntrl,
        c::isxdigit,
        c::isblank,
        c::isgraph,
    ];
    for (byte, (bits, upper, lower)) in CTYPE.iter().enumerate() {
        let byte = byte as i32;
        for (bit, test) in tests.iter().enumerate() {
            assert_eq!(
                test(byte),
                bits & (1 << bit) != 0,
                "byte {byte} class {bit}"
            );
        }
        assert_eq!(c::toupper(byte), i32::from(*upper), "{byte}");
        assert_eq!(c::tolower(byte), i32::from(*lower), "{byte}");
    }
    assert!(!c::isalpha(c::EOF) && c::toupper(c::EOF) == c::EOF);
}

/// Reading with `fopen`/`fgets`/`fread`/`getc`, writing with
/// `rt_fopen_write` (`w` empties, `a` adds), and the errors glibc sets.
#[test]
fn files_read_and_write_like_stdio() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    let p = path.to_str().unwrap().as_bytes();
    let w = c::rt_fopen_write(p, b"w").unwrap();
    assert_eq!(
        c::fprintf(&w, b"%s %d\n", &[Arg::Str(b"one"), Arg::Int(1)]),
        6
    );
    assert_eq!(c::fputs(b"two\nthree", &w), 1);
    assert_eq!(c::fclose(w), 0);
    let a = c::rt_fopen_write(p, b"a").unwrap();
    assert_eq!(c::fputc(i32::from(b'!'), &a), i32::from(b'!'));
    assert_eq!(c::fclose(a), 0);
    let r = c::fopen(p, b"r").unwrap();
    assert_eq!(c::fgets(100, &r).unwrap(), b"one 1\n");
    assert_eq!(c::fgets(3, &r).unwrap(), b"tw");
    assert_eq!(c::getc(&r), i32::from(b'o'));
    assert_eq!(c::fread(100, &r), b"\nthree!");
    assert!(c::fgets(100, &r).is_none() && c::feof(&r) && !c::ferror(&r));
    assert_eq!(c::getc(&r), c::EOF);
    // Missing file, folder, and a mode fopen does not take.
    assert!(c::fopen(b"/nonexistent-rustport/x", b"r").is_none());
    assert_eq!(c::errno(), c::ENOENT);
    let d = c::fopen(dir.path().to_str().unwrap().as_bytes(), b"rb").unwrap();
    assert_eq!(c::fread(10, &d), b"");
    assert!(c::ferror(&d));
    assert_eq!(c::errno(), c::EISDIR);
    assert!(c::fopen(p, b"w").is_none());
    assert_eq!(c::errno(), c::EINVAL);
    assert!(c::rt_fopen_write(dir.path().to_str().unwrap().as_bytes(), b"w").is_none());
    assert_eq!(c::errno(), c::EISDIR);
    assert_eq!(c::strerror(c::errno()), b"Is a directory");
}

/// `fgets` sizes as glibc reads them (issue #28): 0 gives NULL, 1 an
/// empty line, then up to `size - 1` bytes.
#[test]
fn fgets_sizes_match_glibc() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.txt");
    std::fs::write(&path, "ab\ncd\n").unwrap();
    for (size, want) in FGETS {
        let f = c::fopen(path.to_str().unwrap().as_bytes(), b"r").unwrap();
        assert_eq!(c::fgets(*size, &f).as_deref(), *want, "size {size}");
        assert_eq!(c::fclose(f), 0);
    }
}

/// Text ends at its NUL for `%s`, `puts` and `fputs`, as when a whole
/// `snprintf` buffer is passed (issue #28); `puts` returns what glibc 2.39
/// returns, the bytes written with the newline (`puts("hello")` is 6).
#[test]
fn strings_end_at_their_nul() {
    let mut buf = [b'z'; 8];
    c::snprintf(&mut buf, 8, b"ab", &[]);
    assert_eq!(&buf[..4], b"ab\0z");
    assert_eq!(c::format(b"[%s]", &[Arg::Str(&buf)]), b"[ab]");
    assert_eq!(c::format(b"[%.10s]", &[Arg::Str(&buf)]), b"[ab]");
    assert_eq!(c::c_str(b"no nul"), b"no nul");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.txt");
    let w = c::rt_fopen_write(path.to_str().unwrap().as_bytes(), b"w").unwrap();
    assert_eq!(c::fputs(&buf, &w), 1);
    assert_eq!(c::fclose(w), 0);
    assert_eq!(std::fs::read(&path).unwrap(), b"ab");
    assert_eq!(c::puts(b"hello\0junk"), 6);
    assert_eq!(c::puts(b""), 1);
    assert_eq!(c::fflush(&c::stdout()), 0);
}

/// A file opened for writing and never closed still gets its text when
/// the program ends (`exit` runs `fflush(NULL)`), even when the program no
/// longer holds the `FILE` (issue #28). Full buffers go out in whole
/// 4096-byte blocks, the rest waits, as in glibc.
#[test]
fn unclosed_files_are_written_at_exit_in_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("left-open.txt");
    let w = c::rt_fopen_write(path.to_str().unwrap().as_bytes(), b"w").unwrap();
    let text = vec![b'x'; 5000];
    assert_eq!(c::fwrite(&text, &w), 5000);
    assert_eq!(std::fs::read(&path).unwrap().len(), 4096);
    // The buffer is exactly full: glibc writes it when the next byte comes.
    assert_eq!(c::fwrite(&text[..3192], &w), 3192);
    assert_eq!(std::fs::read(&path).unwrap().len(), 4096);
    c::fputs(b"tail", &w);
    drop(w);
    assert_eq!(c::fflush_all(), 0);
    assert_eq!(std::fs::read(&path).unwrap().len(), 8196);
    // A closed file is not written again, and leaves the list of open
    // files (the dropped one above stays until the program ends).
    let closed = dir.path().join("closed.txt");
    let before = c::open_files();
    let w = c::rt_fopen_write(closed.to_str().unwrap().as_bytes(), b"w").unwrap();
    assert_eq!(c::open_files(), before + 1);
    c::fputs(b"once", &w);
    assert_eq!(c::fclose(w), 0);
    assert_eq!(c::open_files(), before);
    std::fs::write(&closed, "changed").unwrap();
    assert_eq!(c::fflush_all(), 0);
    assert_eq!(std::fs::read(&closed).unwrap(), b"changed");
}

/// When glibc writes a buffered stream out, against `BUFFERING`: the file
/// size after every call, and where unbuffered writes to the same file
/// (stderr, under `> f 2>&1`) land between its blocks. A buffer exactly
/// full waits for the next byte; `fwrite` and `fputs` write whole blocks
/// at once. `fprintf(f, "%s", s)` is byte by byte: built as the samples
/// are (gcc -O2, `_FORTIFY_SOURCE`) it stays `__fprintf_chk` (issue #35).
#[test]
fn buffering_and_order_match_glibc() {
    let dir = tempfile::tempdir().unwrap();
    for (k, (ops, sizes, runs)) in BUFFERING.iter().enumerate() {
        let path = dir.path().join(format!("b{k}"));
        let f = c::rt_fopen_write(path.to_str().unwrap().as_bytes(), b"a").unwrap();
        let mut other = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        let mut got = Vec::new();
        for &(op, n) in *ops {
            let text = vec![op; n];
            match op {
                b'w' => assert_eq!(c::fwrite(&text, &f), n),
                b's' => assert_eq!(c::fputs(&text, &f), 1),
                b'c' => {
                    for &b in &text {
                        c::fputc(i32::from(b), &f);
                    }
                }
                b'f' => {
                    c::fprintf(&f, b"%s%s", &[Arg::Str(b""), Arg::Str(&text)]);
                }
                b'g' => {
                    c::fprintf(&f, b"%s", &[Arg::Str(&text)]);
                }
                b'F' => assert_eq!(c::fflush(&f), 0),
                b'E' => std::io::Write::write_all(&mut other, &text).unwrap(),
                _ => unreachable!("{op}"),
            }
            got.push(std::fs::metadata(&path).unwrap().len());
        }
        assert_eq!(c::fclose(f), 0);
        got.push(std::fs::metadata(&path).unwrap().len());
        assert_eq!(got, *sizes, "{ops:?}");
        let mut found: Vec<(u8, usize)> = Vec::new();
        for b in std::fs::read(&path).unwrap() {
            match found.last_mut() {
                Some((x, n)) if *x == b => *n += 1,
                _ => found.push((b, 1)),
            }
        }
        assert_eq!(found, *runs, "{ops:?}");
    }
}

/// `printf` adds its bytes one by one, as `vfprintf` does; the `puts` gcc
/// and clang make of `printf("%s\n", s)` and `printf("text\n")` writes the
/// same blocks (its newline is the next byte). The sizes were measured on
/// glibc 2.39 with a C program making the same calls, stdout a file; here
/// a file stands in for stdout.
#[test]
fn printf_buffers_like_glibc() {
    let dir = tempfile::tempdir().unwrap();
    // 10 bytes wait (a `printf` the compiler keeps), then `fmt`: the file
    // size after it.
    let size_after = |name: &str, fmt: &[u8], args: &[Arg]| {
        let path = dir.path().join(name);
        let f = c::rt_fopen_write(path.to_str().unwrap().as_bytes(), b"w").unwrap();
        c::printf_to(&f, b"%s", &[Arg::Str(&[b'a'; 10])]);
        c::printf_to(&f, fmt, args);
        let size = std::fs::metadata(&path).unwrap().len();
        assert_eq!(c::fclose(f), 0);
        size
    };
    // glibc 2.39, the program built with gcc -O0, gcc -O2 and clang-18
    // -O2 alike (stdout a file): 10 + 8182 bytes fill two buffers; the
    // second is written when a next byte comes (the newline, whether the
    // compiler made the call `puts` or not), else it waits.
    let text = vec![b'p'; 8182];
    let mut line = text.clone();
    line.push(b'\n');
    assert_eq!(size_after("a", b"%s\n", &[Arg::Str(&text)]), 8192);
    assert_eq!(size_after("b", &line, &[]), 8192);
    assert_eq!(
        size_after("c", b"%s%s\n", &[Arg::Str(b""), Arg::Str(&text)]),
        8192
    );
    assert_eq!(size_after("d", b"%s", &[Arg::Str(&text)]), 4096);
    assert_eq!(size_after("e", b"\n", &[]), 0);
}
