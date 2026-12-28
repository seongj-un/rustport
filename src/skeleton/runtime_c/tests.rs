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

/// `strtoul`, `strtof` and their kin against glibc (issue #184); `atol` and
/// `atof` are `strtol` in base 10 and `strtod` in C too.
#[test]
fn strtoul_strtof_atol_and_atof_match_glibc() {
    for (s, base, value, read, errno) in STRTOUL {
        c::set_errno(0);
        let shown = String::from_utf8_lossy(s);
        assert_eq!(c::strtoul(s, *base), (*value, *read), "{shown}");
        assert_eq!(c::errno(), *errno, "{shown}");
    }
    for (s, bits, read, errno) in STRTOF {
        c::set_errno(0);
        let shown = String::from_utf8_lossy(s);
        let (v, n) = c::strtof(s);
        assert_eq!(n, *read, "{shown}");
        // A NaN's payload is not kept: nothing prints it.
        let want = f32::from_bits(*bits);
        if want.is_nan() {
            assert!(v.is_nan() && v.is_sign_negative() == want.is_sign_negative());
        } else {
            assert_eq!(v.to_bits(), *bits, "{shown}: {v}");
        }
        assert_eq!(c::errno(), *errno, "{shown}");
    }
    for (s, _, value, read, _) in STRTOL.iter().filter(|row| row.1 == 10) {
        assert_eq!(c::atol(s), *value, "{}", String::from_utf8_lossy(s));
        assert_eq!(c::strtoll(s, 10), (*value, *read));
    }
    for (s, value, ..) in STRTOD.iter().filter(|row| !row.1.is_nan()) {
        assert_eq!(c::atof(s), *value, "{}", String::from_utf8_lossy(s));
    }
}

/// A `float` keeps 24 bits: a hexadecimal number with more is refused, not
/// rounded twice.
#[test]
#[should_panic(expected = "outside rustport v1")]
fn strtof_refuses_a_hexadecimal_number_past_a_float() {
    c::strtof(b"0x1.0000011p0");
}

/// The variables of one scan, each filled with 0x5a, by the kinds of
/// `c_expected.c`; `scan` runs on them and their bytes come back.
fn scan_into(kinds: &[u8], scan: impl FnOnce(&mut [c::In]) -> i32) -> (i32, Vec<Vec<u8>>) {
    let mut bytes = vec![[0x5au8; 24]; kinds.len()];
    let mut texts = bytes.clone();
    let mut i8s = vec![0x5ai8; kinds.len()];
    let mut i16s = vec![0x5a5ai16; kinds.len()];
    let mut i32s = vec![0x5a5a_5a5ai32; kinds.len()];
    let mut i64s = vec![0x5a5a_5a5a_5a5a_5a5ai64; kinds.len()];
    let mut f32s = vec![f32::from_bits(0x5a5a_5a5a); kinds.len()];
    let mut f64s = vec![f64::from_bits(0x5a5a_5a5a_5a5a_5a5a); kinds.len()];
    let got = {
        let mut places = Vec::new();
        let (mut a, mut b, mut c4, mut d, mut e, mut f, mut g) = (
            i8s.iter_mut(),
            i16s.iter_mut(),
            i32s.iter_mut(),
            i64s.iter_mut(),
            f32s.iter_mut(),
            f64s.iter_mut(),
            texts.iter_mut(),
        );
        for kind in kinds {
            places.push(match kind {
                b'b' => c::In::I8(a.next().unwrap()),
                b'h' => c::In::I16(b.next().unwrap()),
                b'i' => c::In::I32(c4.next().unwrap()),
                b'l' => c::In::I64(d.next().unwrap()),
                b'f' => c::In::F32(e.next().unwrap()),
                b'd' => c::In::F64(f.next().unwrap()),
                _ => c::In::Str(g.next().unwrap()),
            });
        }
        scan(&mut places)
    };
    let mut at = std::collections::BTreeMap::new();
    let mut out = Vec::new();
    for (kind, all) in kinds.iter().zip(&mut bytes) {
        let k = at.entry(kind).or_insert(0usize);
        let value: Vec<u8> = match kind {
            b'b' => i8s[*k].to_le_bytes().to_vec(),
            b'h' => i16s[*k].to_le_bytes().to_vec(),
            b'i' => i32s[*k].to_le_bytes().to_vec(),
            b'l' => i64s[*k].to_le_bytes().to_vec(),
            b'f' => f32s[*k].to_le_bytes().to_vec(),
            b'd' => f64s[*k].to_le_bytes().to_vec(),
            _ => {
                *all = texts[*k];
                all.to_vec()
            }
        };
        *k += 1;
        out.push(value);
    }
    (got, out)
}

/// `fscanf` and `sscanf` against glibc (issue #184): what they return, what
/// they store and leave alone, what stays unread, `errno`.
#[test]
fn scanf_conversions_match_glibc() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in");
    for (fmt, kinds, input, returned, stored, left, errno) in SCANF {
        let shown = format!(
            "{:?} of {:?}",
            String::from_utf8_lossy(fmt),
            String::from_utf8_lossy(input)
        );
        std::fs::write(&path, input).unwrap();
        let f = c::fopen(path.to_str().unwrap().as_bytes(), b"r").unwrap();
        c::set_errno(0);
        let (got, values) = scan_into(kinds, |places| c::stdin::fscanf(&f, fmt, places));
        assert_eq!(c::errno(), *errno, "{shown}");
        assert_eq!(
            (got, &values[..]),
            (*returned, &to_vecs(stored)[..]),
            "{shown}"
        );
        assert_eq!(c::fread(1000, &f).len(), *left, "{shown}");
        if !input.contains(&0) {
            let (got, values) = scan_into(kinds, |places| c::sscanf(input, fmt, places));
            assert_eq!(
                (got, &values[..]),
                (*returned, &to_vecs(stored)[..]),
                "{shown}"
            );
        }
    }
}

fn to_vecs(rows: &[&[u8]]) -> Vec<Vec<u8>> {
    rows.iter().map(|r| r.to_vec()).collect()
}

/// Text into a `Vec<u8>`: without the NUL, up to the C array's size, which
/// needs room for the NUL (`%c` has none).
#[test]
fn scanf_text_goes_into_a_vec_without_its_nul() {
    let mut name = b"old".to_vec();
    let mut n = 7u32;
    let got = c::sscanf(
        b"abcd 5",
        b"%s %u",
        &mut [c::In::Text(&mut name, 5), c::In::U32(&mut n)],
    );
    assert_eq!((got, &name[..], n), (2, &b"abcd"[..], 5));
    assert_eq!(
        c::sscanf(b"  ", b"%s", &mut [c::In::Text(&mut name, 5)]),
        c::EOF
    );
    assert_eq!(name, b"abcd");
    assert_eq!(
        c::sscanf(b"xyz", b"%3c", &mut [c::In::Text(&mut name, 3)]),
        1
    );
    assert_eq!(name, b"xyz");
}

/// What C leaves undefined stops the program with the reason: a text one
/// byte too long for its array (the longest that fits passes), a variable
/// of another width, a missing variable, `%i` of `0b1`, a conversion the
/// frontend refuses.
#[test]
fn scanf_stops_where_c_is_undefined() {
    let stops = |s: &[u8], fmt: &[u8], places: &mut [c::In]| {
        let run = std::panic::AssertUnwindSafe(|| c::sscanf(s, fmt, places));
        let why = std::panic::catch_unwind(run).unwrap_err();
        let why = why.downcast::<String>().map_or_else(
            |why| why.downcast::<&str>().unwrap().to_string(),
            |why| *why,
        );
        assert!(why.contains("outside rustport v1"), "{why}");
        why
    };
    let mut buf = [0u8; 4];
    assert_eq!(c::sscanf(b"abc", b"%s", &mut [c::In::Str(&mut buf)]), 1);
    assert_eq!(&buf, b"abc\0");
    let why = stops(b"abcd", b"%s", &mut [c::In::Str(&mut buf)]);
    assert!(why.contains("longer than its array"), "{why}");
    let mut text = Vec::new();
    stops(b"abcd", b"%[a-z]", &mut [c::In::Text(&mut text, 4)]);
    let mut byte = 0u8;
    stops(b"ab", b"%2c", &mut [c::In::U8(&mut byte)]);
    let mut wide = 0i64;
    let why = stops(b"5", b"%d", &mut [c::In::I64(&mut wide)]);
    assert!(why.contains("another type"), "{why}");
    stops(b"5", b"%f", &mut [c::In::I32(&mut 0)]);
    stops(b"5 6", b"%d %d", &mut [c::In::I32(&mut 0)]);
    stops(b"0b1", b"%i", &mut [c::In::I32(&mut 0)]);
    stops(b"nan(1)", b"%lf", &mut [c::In::F64(&mut 0.0)]);
    stops(b"5", b"\xc3\xa9%d", &mut [c::In::I32(&mut 0)]);
    stops(b"5", b"%p", &mut [c::In::I64(&mut wide)]);
    stops(b"5", b"%Lf", &mut [c::In::F64(&mut 0.0)]);
}

/// `getline` against glibc (issue #184): the length, the size `cap` grows
/// to and the line itself, over lines longer than a 4096-byte block, with
/// NUL bytes and with no newline at the end; at the end of the input the
/// line stays as it was.
#[test]
fn getline_matches_glibc() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in");
    for (k, (skip, cap, runs, calls)) in GETLINE.iter().enumerate() {
        let text: Vec<u8> = runs.iter().flat_map(|&(b, n)| vec![b; n]).collect();
        std::fs::write(&path, &text).unwrap();
        let f = c::fopen(path.to_str().unwrap().as_bytes(), b"r").unwrap();
        for _ in 0..*skip {
            c::getc(&f);
        }
        let mut rest = text[*skip..].split_inclusive(|&b| b == b'\n');
        let (mut line, mut cap) = (b"before".to_vec(), *cap);
        let mut last = line.clone();
        for (returned, grown) in *calls {
            let got = c::stdin::getline(&mut line, &mut cap, &f);
            assert_eq!((got, cap), (*returned, *grown), "case {k}");
            if got >= 0 {
                last = rest.next().unwrap().to_vec();
                assert_eq!(line.len() as isize, got);
            }
            assert_eq!(line, last, "case {k}");
        }
        assert!(rest.next().is_none() && c::feof(&f), "case {k}");
    }
}

/// `fscanf`, `getc`, `fgets` and `getline` take their bytes from one
/// buffer: a byte that did not match is the next one read (issue #184).
#[test]
fn reads_by_turns_share_one_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in");
    std::fs::write(&path, BY_TURNS_TEXT).unwrap();
    let f = c::fopen(path.to_str().unwrap().as_bytes(), b"r").unwrap();
    let (mut a, mut b, mut line, mut cap) = (0, 0, Vec::new(), 0);
    let mut got: Vec<Vec<u8>> = Vec::new();
    let n = c::stdin::fscanf(&f, b"%d", &mut [c::In::I32(&mut a)]);
    got.push(format!("{n} {a}").into());
    got.push(c::getc(&f).to_string().into());
    let mut next_line = |got: &mut Vec<Vec<u8>>| {
        let n = c::stdin::getline(&mut line, &mut cap, &f);
        let text = if n < 0 {
            Vec::new()
        } else {
            [b" ", &line[..]].concat()
        };
        got.push([n.to_string().as_bytes(), &text].concat());
    };
    next_line(&mut got);
    let n = c::stdin::fscanf(&f, b"%d", &mut [c::In::I32(&mut a)]);
    got.push(format!("{n} {a}").into());
    got.push(c::fgets(5, &f).unwrap());
    next_line(&mut got);
    let n = c::stdin::fscanf(
        &f,
        b"x=%d;y=%d",
        &mut [c::In::I32(&mut a), c::In::I32(&mut b)],
    );
    got.push(format!("{n} {a} {b}").into());
    next_line(&mut got);
    next_line(&mut got);
    got.push(i32::from(c::feof(&f)).to_string().into());
    next_line(&mut got);
    let n = c::stdin::fscanf(&f, b"%d", &mut [c::In::I32(&mut a)]);
    got.push(n.to_string().into());
    assert_eq!(got, to_vecs(BY_TURNS));
}

/// glibc 2.39 ends a `nan` at its last letter without looking further, so
/// `feof` is not set yet; it looks past every other number.
#[test]
fn fscanf_meets_the_end_of_the_input_where_glibc_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in");
    for (text, met) in [
        ("nan", false),
        ("inf", true),
        ("1.5", true),
        ("1.5 ", false),
    ] {
        std::fs::write(&path, text).unwrap();
        let f = c::fopen(path.to_str().unwrap().as_bytes(), b"r").unwrap();
        let mut v = 0.0;
        assert_eq!(c::stdin::fscanf(&f, b"%lf", &mut [c::In::F64(&mut v)]), 1);
        assert_eq!((v.is_nan(), c::feof(&f)), (text == "nan", met), "{text}");
        assert_eq!(c::stdin::fscanf(&f, b"%lf", &mut [c::In::F64(&mut v)]), -1);
        assert!(c::feof(&f), "{text}");
    }
}

/// Reading from a folder fails as in glibc: -1 or `EOF`, `EISDIR`.
#[test]
fn getline_and_fscanf_fail_on_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let f = c::fopen(dir.path().to_str().unwrap().as_bytes(), b"r").unwrap();
    let (mut line, mut cap) = (Vec::new(), 0);
    assert_eq!(c::stdin::getline(&mut line, &mut cap, &f), -1);
    assert_eq!((c::errno(), c::ferror(&f)), (c::EISDIR, true));
    let mut n = 3;
    assert_eq!(
        c::stdin::fscanf(&f, b"%d", &mut [c::In::I32(&mut n)]),
        c::EOF
    );
    assert_eq!(n, 3);
}

/// The bytes `c_positions.c` writes into its file: lines of 37 bytes with
/// short numbers, and bytes a `char` sees as `EOF`.
fn position_text(len: usize) -> Vec<u8> {
    let byte = |i: usize| match i {
        _ if i % 37 == 36 => b'\n',
        _ if i % 41 == 40 => 0xff,
        _ if i % 5 == 4 => b' ',
        _ => b'0' + (i % 10) as u8,
    };
    (0..len).map(byte).collect()
}

/// The hash `c_positions.c` prints instead of the bytes.
fn position_hash(bytes: &[u8]) -> u32 {
    let mix = |h: u32, b: &u8| (h ^ u32::from(*b)).wrapping_mul(16_777_619);
    bytes.iter().fold(2_166_136_261, mix)
}

/// What a C program prints, built with this machine's `cc` in `dir` and run
/// there.
fn output_of_c(dir: &std::path::Path, source: &str, args: &[&str]) -> String {
    let run = |argv: &[&str]| {
        let run = crate::exec::run(&crate::exec::Spec {
            argv: argv.iter().map(std::ffi::OsString::from).collect(),
            cwd: dir.to_path_buf(),
            env: crate::exec::Env::Inherit {
                remove: Vec::new(),
                remove_prefixes: Vec::new(),
            },
            stdin: crate::exec::Stdin::Null,
            timeout: std::time::Duration::from_secs(120),
            output_cap: 16 * 1024 * 1024,
            limits: None,
            confine: None,
        })
        .unwrap();
        let errors = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{argv:?}: {:?} {errors}", run.status);
        String::from_utf8(run.stdout).unwrap()
    };
    std::fs::write(dir.join("program.c"), source).unwrap();
    run(&["cc", "-O2", "-o", "program", "program.c"]);
    let program = dir.join("program");
    let mut argv = vec![program.to_str().unwrap()];
    argv.extend(args);
    run(&argv)
}

/// Issue #219: of several elements equal to the key `bsearch_by` gives the
/// one the C library of this machine gives (`c_bsearch.c`, built with
/// `cc`), after the same comparisons: every table of up to 64 elements with
/// one run of keys, or none, and tables that are not sorted.
/// `binary_search_by` gives the third of three equal ones.
#[test]
fn bsearch_by_finds_what_the_c_library_finds() {
    let by_id = |key: i32| move |e: &(i32, char)| key - e.0;
    let table = [(7, 'a'), (7, 'b'), (7, 'c'), (9, 'd')];
    assert_eq!(c::bsearch_by(&table[..3], by_id(7)), Some(1));
    assert_eq!(c::bsearch_by(&table, by_id(9)), Some(3));
    assert_eq!(c::bsearch_by(&table, by_id(8)), None);
    assert_eq!(c::bsearch_by(&table[..0], by_id(7)), None);

    let dir = tempfile::tempdir().unwrap();
    let theirs = output_of_c(dir.path(), include_str!("c_bsearch.c"), &[]);
    let mut theirs = theirs.lines();
    let mut same = |table: &[i32], key: i32| {
        let table: Vec<(usize, i32)> = table.iter().copied().enumerate().collect();
        let mut ours = String::new();
        let found = c::bsearch_by(&table, |&(at, value)| {
            ours += &format!("{at} ");
            key - value
        });
        ours += &format!("= {}", found.map_or(-1, |at| at as i64));
        assert_eq!(Some(ours.as_str()), theirs.next(), "{key} in {table:?}");
    };
    for n in 0..=64usize {
        for from in 0..=n {
            for to in from..=n {
                let number = |i: usize| match i {
                    _ if i < from => 0,
                    _ if i < to => 1,
                    _ => 2,
                };
                same(&(0..n).map(number).collect::<Vec<i32>>(), 1);
            }
        }
    }
    for n in 1..=64 {
        let table: Vec<i32> = (0..n).map(|i| i * 7 % n).collect();
        (0..n).for_each(|key| same(&table, key));
    }
    assert_eq!(theirs.next(), None);
}

/// Issue #318: `fseek`, `ftell`, `rewind` and `ungetc` among the other calls
/// on a file give what the C library of this machine gives: 600 random
/// cases of 16 calls, made here on the runtime and by `c_positions.c`, built
/// with `cc`. The numbers are the same in every run.
#[test]
fn positions_match_the_c_library() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ours");
    let name = path.to_str().unwrap().as_bytes();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut roll = |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n) as i64
    };
    let mut script = String::new();
    // What each call gave, and where in the script its case starts.
    let mut ours: Vec<(usize, String)> = Vec::new();
    for _ in 0..600 {
        let start = script.len();
        let size = [0, 1, 40, 4095, 4096, 4100, 9000][roll(7) as usize];
        let mode = ["r", "r", "w", "a"][roll(4) as usize];
        script += &format!("o {size} 0 {mode}\n");
        std::fs::write(&path, position_text(size)).unwrap();
        let (f, calls) = if mode == "r" {
            (c::fopen(name, b"r").unwrap(), "sssttwggllrrniuuue")
        } else {
            let f = c::rt_fopen_write(name, mode.as_bytes()).unwrap();
            (f, "sssttwccbbbfzzze")
        };
        let (mut line, mut cap) = (Vec::new(), 0);
        let mut put_back = false;
        for _ in 0..16 {
            let call = char::from(calls.as_bytes()[roll(calls.len() as u64) as usize]);
            let some = [1, 5, 60, 4095, 4096, 4097, 5000][roll(7) as usize];
            let (a, b) = match call {
                // C does not say what a move that fails does to a byte put
                // back: these do not fail.
                's' if put_back && roll(2) == 0 => (roll(12000), 0),
                's' if put_back => (roll(400), 1),
                's' => match roll(8) {
                    0..=2 => (roll(12000) - 200, 0),
                    3 | 4 => (roll(400) - 200, 1),
                    5 => (roll(9000) - 4500, 1),
                    6 => (200 - roll(9000), 2),
                    // 3 is none of the three.
                    _ => (0, roll(4)),
                },
                'l' => (some + 1, 0),
                'r' => (some, 0),
                'u' if roll(6) == 0 => (i64::from(c::EOF), 0),
                'u' if roll(2) == 0 => (48 + roll(10), 0),
                'u' => (1 + roll(255), 0),
                'c' | 'b' => (some, 65 + roll(26)),
                _ => (0, 0),
            };
            // C does not say where a stream is before its first byte.
            if call == 'u' && c::stdin::ftell(&f) < 1 {
                continue;
            }
            put_back = match call {
                's' | 'w' => false,
                _ => put_back || call == 'u',
            };
            script += &format!("{call} {a} {b}\n");
            c::set_errno(0);
            let (got, seen) = match call {
                'g' => (i64::from(c::getc(&f)), 0),
                'l' => c::fgets(a as usize, &f)
                    .map_or((-1, 0), |text| (text.len() as i64, position_hash(&text))),
                'r' => {
                    let text = c::fread(a as usize, &f);
                    (text.len() as i64, position_hash(&text))
                }
                'n' => match c::stdin::getline(&mut line, &mut cap, &f) {
                    n if n > 0 => (n as i64, position_hash(&line)),
                    n => (n as i64, 0),
                },
                'i' => {
                    let mut n = 0;
                    let got = c::stdin::fscanf(&f, b"%d", &mut [c::In::I32(&mut n)]);
                    (i64::from(got), n as u32)
                }
                's' => (i64::from(c::stdin::fseek(&f, a, b as i32)), 0),
                't' => (c::stdin::ftell(&f), 0),
                'w' => {
                    c::stdin::rewind(&f);
                    (0, 0)
                }
                'u' => (i64::from(c::stdin::ungetc(a as i32, &f)), 0),
                'e' => (i64::from(c::feof(&f)) + 2 * i64::from(c::ferror(&f)), 0),
                'c' => {
                    let mut put = 0;
                    for _ in 0..a {
                        put = c::fputc(b as i32, &f);
                    }
                    (i64::from(put), 0)
                }
                'b' => (c::fwrite(&vec![b as u8; a as usize], &f) as i64, 0),
                'f' => (i64::from(c::fflush(&f)), 0),
                _ => (std::fs::metadata(&path).unwrap().len() as i64, 0),
            };
            ours.push((start, format!("{call} {got} {seen} {}", c::errno())));
        }
        let closed = c::fclose(f);
        let all = std::fs::read(&path).unwrap();
        let end = format!("end {closed} {} {}", all.len(), position_hash(&all));
        ours.push((start, end));
    }

    std::fs::write(dir.path().join("script"), &script).unwrap();
    let source = include_str!("c_positions.c");
    let theirs = output_of_c(dir.path(), source, &["theirs", "script"]);
    assert_eq!(theirs.lines().count(), ours.len());
    let mut before = Vec::new();
    for ((start, ours), theirs) in ours.iter().zip(theirs.lines()) {
        let case: Vec<&str> = script[*start..].lines().take(17).collect();
        assert_eq!(ours, theirs, "after {before:?} of the case {case:?}");
        before.push(theirs);
        if theirs.starts_with("end") {
            before.clear();
        }
    }
}

/// Issue #318: the size of a file by its end, positions the file does not
/// have, and a pipe, which has none.
#[test]
fn a_move_that_fails_leaves_the_stream_where_it_was() {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "one 1\ntwo\n").unwrap();
    let f = c::fopen(path.to_str().unwrap().as_bytes(), b"r").unwrap();
    assert_eq!(c::fgets(100, &f).unwrap(), b"one 1\n");
    assert_eq!(c::stdin::ftell(&f), 6);
    assert_eq!(c::stdin::fseek(&f, 0, c::stdin::SEEK_END), 0);
    assert_eq!((c::stdin::ftell(&f), c::feof(&f)), (10, false));
    assert_eq!((c::getc(&f), c::feof(&f)), (c::EOF, true));
    for (offset, whence) in [
        (-1, c::stdin::SEEK_SET),
        (-11, c::stdin::SEEK_CUR),
        (-11, c::stdin::SEEK_END),
        (0, 3),
    ] {
        c::set_errno(0);
        assert_eq!(c::stdin::fseek(&f, offset, whence), -1, "{offset} {whence}");
        assert_eq!(c::errno(), c::EINVAL, "{offset} {whence}");
        assert_eq!((c::stdin::ftell(&f), c::feof(&f)), (10, true));
    }
    c::stdin::rewind(&f);
    assert_eq!((c::stdin::ftell(&f), c::feof(&f)), (0, false));
    assert_eq!(c::fread(100, &f), b"one 1\ntwo\n");

    let (read, mut write) = std::io::pipe().unwrap();
    let pipe = format!("/proc/self/fd/{}", read.as_raw_fd());
    let f = c::fopen(pipe.as_bytes(), b"r").unwrap();
    write.write_all(b"ab").unwrap();
    drop(write);
    assert_eq!(c::getc(&f), i32::from(b'a'));
    c::set_errno(0);
    assert_eq!(c::stdin::fseek(&f, 0, c::stdin::SEEK_SET), -1);
    assert_eq!(c::strerror(c::errno()), b"Illegal seek");
    assert_eq!(c::stdin::ftell(&f), -1);
    assert_eq!(c::stdin::ungetc(i32::from(b'x'), &f), i32::from(b'x'));
    assert_eq!((c::fread(100, &f), c::feof(&f)), (b"xb".to_vec(), true));
    c::stdin::rewind(&f);
    assert!(!c::feof(&f));
}

/// Issue #316: `fread` may be handed any size, as C code with a size of its
/// own does; after a byte was read the sum overflowed.
#[test]
fn a_read_of_any_size_after_a_byte_gives_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "abc").unwrap();
    let f = c::fopen(path.to_str().unwrap().as_bytes(), b"r").unwrap();
    assert_eq!(c::getc(&f), i32::from(b'a'));
    assert_eq!(
        (c::fread(usize::MAX, &f), c::feof(&f)),
        (b"bc".to_vec(), true)
    );
}

/// Issue #316: a file on tmpfs may be at `LONG_MAX`, and a byte that waits
/// to be written is past every position.
#[test]
fn a_position_past_the_last_one_is_an_error() {
    let dir = tempfile::tempdir_in("/dev/shm").unwrap();
    let path = dir.path().join("a.txt");
    let f = c::rt_fopen_write(path.to_str().unwrap().as_bytes(), b"w").unwrap();
    assert_eq!(c::stdin::fseek(&f, i64::MAX, c::stdin::SEEK_SET), 0);
    assert_eq!(c::stdin::ftell(&f), i64::MAX);
    assert_eq!(c::fputc(i32::from(b'x'), &f), i32::from(b'x'));
    c::set_errno(0);
    assert_eq!((c::stdin::ftell(&f), c::errno()), (-1, c::EINVAL));
}

/// Issue #316: each byte put back before the first one moved all the others,
/// so the time grew with the square of their number. They come back last
/// first, then the file.
#[test]
fn a_million_bytes_put_back_do_not_move_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "end").unwrap();
    let f = c::fopen(path.to_str().unwrap().as_bytes(), b"r").unwrap();
    let bytes: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
    let started = std::time::Instant::now();
    for &byte in &bytes {
        assert_eq!(c::stdin::ungetc(i32::from(byte), &f), i32::from(byte));
    }
    let took = started.elapsed();
    let mut wanted: Vec<u8> = bytes.into_iter().rev().collect();
    wanted.extend_from_slice(b"end");
    assert!(c::fread(2_000_000, &f) == wanted);
    assert!(took.as_secs() < 10, "{took:?}");
}

/// `rand` gives glibc's numbers for a seed, and those of seed 1 without
/// `srand` (issue #184). Each test has its own thread, so its own state.
#[test]
fn rand_matches_glibc() {
    assert_eq!([c::rand(), c::rand(), c::rand()], RAND_UNSEEDED);
    for (seed, first, thousandth) in RAND {
        c::srand(*seed);
        let numbers: Vec<i32> = (0..1000).map(|_| c::rand()).collect();
        assert_eq!(numbers[..5], first[..], "{seed}");
        assert_eq!(numbers[999], *thousandth, "{seed}");
        assert!(numbers.iter().all(|n| (0..=c::RAND_MAX).contains(n)));
    }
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
