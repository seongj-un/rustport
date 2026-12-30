//! The streams of characters and lines against JDK 25: the programs of
//! `JvmLines.java`, which wrote `expected_lines.rs`.

use std::cell::Cell;
use std::fs::File;
use std::io::{PipeWriter, Read as _, Seek as _, Write as _};
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::rc::Rc;

use super::collections::sweep;
use super::files::Folder;
use super::io::{brief, broken_pipe, pick, pipe};
use super::streams::{Got, below, call, note, text};
use super::{Cases, Digest, Rng, js, jvm, res, rs};
use jvm::collectors::{counting, flat_mapping, to_list};
use jvm::{
    BufferedReader, Comparator, InputStreamReader, IntStream, Iterator, JString, List, Object,
    Optional, Path, Stream, StringReader, Throwable, files, for_tests,
};

include!("expected_lines.rs");

type Lines = Stream<'static, JString>;

fn all<const N: usize>(calls: [&dyn Fn() -> Got; N]) -> String {
    let one = |body: &dyn Fn() -> Got| super::streams::logged(body) + " ";
    calls.map(one).concat()
}

fn noted<T: Object>(x: T) -> Result<(), Throwable> {
    note("", x);
    Ok(())
}

fn taken<T: Object>(it: &Iterator<T>) -> Got {
    let mut b = String::new();
    while it.has_next() {
        b += &format!("n{}", text(&it.next()?));
    }
    Ok(b)
}

// ------------------------------------------------- strings, Optional

#[test]
fn characters_and_lines_of_a_string_match_the_jdk() {
    let mut c = Cases::of(TEXT_CASES);
    let half = |units: &[u16]| JString::from_units(units);
    let texts = [
        js(""),
        js("abc"),
        js("\u{E9}b\u{E9}"),
        js("\u{100}b"),
        js("\u{1F600}b"),
        half(&[0xD83D, 0x62]),
        half(&[0x61, 0xDE00, 0xD83D]),
        half(&[0x61, 0xD83D, 0xD83D, 0xDE00, 0xDE00]),
    ];
    for (i, s) in texts.iter().enumerate() {
        c.case(&format!("characters {i}"), || {
            all([
                &|| Ok(text(&s.chars().boxed().to_list()?)),
                &|| Ok(text(&s.chars().peek(noted).count()?)),
                &|| Ok(text(&s.chars().peek(noted).skip(1)?.limit(1)?.sum()?)),
                &|| Ok(text(&s.chars().map_to_obj(|c| Ok(c as u16)).to_list()?)),
                &|| Ok(text(&s.code_points().boxed().to_list()?)),
                &|| Ok(text(&s.code_points().peek(noted).count()?)),
                &|| {
                    let sorted = s.code_points().distinct().sorted();
                    Ok(text(&sorted.boxed().to_list()?))
                },
                &|| taken(&s.code_points().peek(noted).iterator()),
                &|| {
                    let first = s.code_points().peek(noted).limit(1)?;
                    Ok(text(&first.boxed().to_list()?))
                },
                &|| {
                    let both = IntStream::concat(&s.chars(), &s.code_points());
                    Ok(text(&both.peek(noted).count()?))
                },
                &|| Ok(text(&s.chars().max()?)),
                &|| {
                    let used = s.chars();
                    used.count()?;
                    Ok(text(&used.count()?))
                },
            ])
        });
    }
    let lines = [
        "",
        "a",
        "a\n",
        "a\nb",
        "a\r\nb\r\n\n",
        "\n",
        "\r",
        "\r\r\n\n",
        "\u{AC00}\n\u{1F600}",
        "a\n\r",
        "\n\na\r",
        "\u{E9}\r\nb\u{2028}c\u{85}d\u{B}e",
    ];
    for (i, s) in lines.into_iter().map(js).enumerate() {
        c.case(&format!("lines {i}"), || {
            all([
                &|| {
                    let shown = s.lines().map(|x| Ok(js("<").concat(x).concat(">")));
                    Ok(text(&shown.to_list()?))
                },
                &|| Ok(text(&s.lines().peek(noted).count()?)),
                &|| Ok(text(&s.lines().peek(noted).limit(1)?.to_list()?)),
                &|| taken(&s.lines().peek(noted).iterator()),
                &|| Ok(text(&s.lines().skip(1)?.find_first()?)),
                &|| {
                    let by = Comparator::reverse_order();
                    Ok(text(&s.lines().sorted_by(&by).to_list()?))
                },
                &|| {
                    let both = Stream::concat(&s.lines(), &s.lines());
                    Ok(text(&both.peek(noted).count()?))
                },
            ])
        });
    }
    c.case("an Optional", || {
        all([
            &|| Ok(text(&Optional::of(1).stream().to_list()?)),
            &|| Ok(text(&Optional::<i32>::empty().stream().to_list()?)),
            &|| Ok(text(&Optional::of(2).stream().peek(noted).count()?)),
            &|| {
                let next = Optional::of(2).stream().peek(noted).map(|x| Ok(x + 1));
                Ok(text(&next.find_first()?))
            },
            &|| {
                let some = Stream::of([Optional::of(3), Optional::empty(), Optional::of(4)]);
                Ok(text(&some.flat_map(|x| Ok(x.stream())).to_list()?))
            },
        ])
    });
    c.report();
}

#[test]
fn the_characters_of_a_string_are_not_copied() {
    // One look at each unit, where the whole text would be copied for each.
    let long = js(&"a".repeat(100_000));
    let copies = jvm::COPIES.get();
    let mut n = 0;
    let it = long.chars().iterator();
    while it.has_next() && it.next().unwrap() == 'a' as i32 {
        n += 1;
    }
    assert_eq!(n, 100_000);
    assert_eq!(long.lines().count().unwrap(), 1);
    assert_eq!(jvm::COPIES.get(), copies);
}

// ------------------------------------------------------------ readers

#[test]
fn the_lines_of_a_reader_match_the_jdk() {
    let mut c = Cases::of(READER_LINES_CASES);
    for size in [1, 2, 3, 8192] {
        let of = || {
            let from = StringReader::new("a\nb\r\nc\nd");
            BufferedReader::with_size(from, size).unwrap()
        };
        let line = |r: &BufferedReader| rs(&jvm::string_of(&r.read_line().unwrap()));
        c.case(&format!("a reader of {size}"), || {
            all([
                &|| Ok(text(&of().lines().to_list()?)),
                &|| Ok(text(&of().lines().peek(noted).count()?)),
                &|| {
                    let r = of();
                    let two = text(&r.lines().limit(2)?.to_list()?) + &line(&r);
                    let last = r.lines().skip(1)?.find_first()?;
                    Ok(two + &text(&last) + &text(&r.lines().to_list()?))
                },
                &|| {
                    let r = of();
                    let any = r.lines().any_match(|x| Ok(x == "b"))?;
                    let b = format!("{any}{}{}", r.read()?, line(&r));
                    Ok(b + &text(&r.lines().find_first()?) + &line(&r))
                },
                &|| {
                    let r = of();
                    let it = r.lines().iterator();
                    let mut b = format!("{}{}", it.has_next(), line(&r));
                    b += &(rs(&it.next()?) + &rs(&it.next()?));
                    b += &format!("{}{}", it.has_next(), call(|| Ok(rs(&it.next()?))));
                    b += &format!("{}{}", it.has_next(), call(|| Ok(rs(&it.next()?))));
                    Ok(b + &line(&r))
                },
                &|| {
                    let r = of();
                    let s = r.lines();
                    r.close()?;
                    Ok(text(&s.to_list()?))
                },
                &|| {
                    let r = of();
                    let s = r.lines().peek(|x| {
                        note("", x);
                        r.close()
                    });
                    Ok(text(&s.to_list()?))
                },
                &|| {
                    let r = of();
                    let s = r.lines();
                    s.close();
                    Ok(line(&r) + &res(s.count()))
                },
                &|| {
                    let r = of();
                    let (s, t) = (r.lines(), r.lines());
                    Ok(text(&s.limit(1)?.to_list()?) + &text(&t.to_list()?))
                },
                &|| {
                    let r = of();
                    let s = r
                        .lines()
                        .peek(|x| noted(x.concat("+=").concat(js(&line(&r)))));
                    Ok(text(&s.to_list()?))
                },
            ])
        });
    }
    c.case("a pipe", || {
        let ends: [fn(Lines) -> Got; 7] = [
            |s| Ok(text(&s.to_list()?)),
            |s| Ok(text(&s.limit(1)?.to_list()?)),
            |s| Ok(text(&s.find_first()?)),
            |s| Ok(text(&s.any_match(|x| Ok(x == "b"))?)),
            |s| Ok(text(&s.skip(1)?.limit(1)?.count()?)),
            |s| Ok(text(&s.iterator().next()?)),
            |s| Ok(text(&s.iterator().has_next())),
        ];
        let mut b = String::new();
        for part in [1, 2, 3, 8] {
            for end in ends {
                let (from, came) = pipe("a\nb\r\nc\n", &[part]);
                let r = BufferedReader::new(InputStreamReader::new(from));
                b += &all([&|| {
                    let at = came.clone();
                    let s = r.lines().peek(move |x| {
                        note("", x.concat("@").concat(js(&at.get().to_string())));
                        Ok(())
                    });
                    Ok(format!("{}@{}", end(s)?, came.get()))
                }]);
            }
        }
        b
    });
    c.case("a pipe that breaks", || {
        let from = InputStreamReader::new(broken_pipe("a\nb\nc", &[2]));
        let r = BufferedReader::new(from);
        all([
            &|| Ok(text(&r.lines().peek(noted).count()?)),
            &|| Ok(text(&r.lines().count()?)),
            &|| Ok(rs(&jvm::string_of(&r.read_line()?))),
        ])
    });
    c.report();
}

// -------------------------------------------------------------- files

fn used(folder: &Folder, name: &str, end: impl Fn(&Lines) -> Got) -> String {
    let got = all([&|| {
        let s = files::lines(&folder.path(name))?;
        let got = end(&s);
        s.close();
        got
    }]);
    got.replace(folder.name(), "~")
}

fn rest(it: &Iterator<JString>) -> Result<i32, Throwable> {
    let mut n = 0;
    while it.has_next() {
        it.next()?;
        n += 1;
    }
    Ok(n)
}

/// Lines that note themselves, and when they are closed.
fn closing() -> Lines {
    let lines = BufferedReader::new(StringReader::new("a\nb\nc"));
    for_tests::lines_closing(&lines, || _ = note("", js("!"))).peek(noted)
}

/// How many lines come after the next one when `closed` is closed then.
fn after(s: &Lines, closed: &Lines) -> Got {
    let it = s.iterator();
    it.next()?;
    closed.close();
    let mut n = 0;
    let rest = jvm::attempt(|| {
        while it.has_next() {
            it.next()?;
            n += 1;
        }
        Ok(())
    });
    Ok(match rest {
        Ok(()) => n.to_string(),
        Err(e) => {
            let (has, next) = (call(|| Ok(text(&it.has_next()))), call(|| taken(&it)));
            format!("{n}{}{has}{next}", rs(&e.to_jstring()))
        }
    })
}

#[test]
fn the_lines_of_a_file_match_the_jdk() {
    let folder = Folder::new("lines");
    let mut c = Cases::of(FILE_LINES_CASES);
    let put = |name: &str, bytes: &[u8]| std::fs::write(folder.join(name), bytes).unwrap();
    put("empty", b"");
    put("lines", b"a\nb\r\n\n\xEA\xB0\x80");
    put("wrong", b"a\nb\n\xFF\nc");
    put("cut", b"a\nb\n\xE0");
    std::fs::create_dir(folder.join("dir")).unwrap();
    for name in ["empty", "lines", "wrong", "cut", "dir", "none", "lines/x"] {
        c.case(name, || {
            let ends: [&dyn Fn(&Lines) -> Got; 10] = [
                &|s| {
                    let shown = s.map(|x| Ok(js("<").concat(x).concat(">")));
                    Ok(text(&shown.to_list()?))
                },
                &|s| Ok(text(&s.peek(noted).count()?)),
                &|s| Ok(text(&s.find_first()?)),
                &|s| Ok(text(&s.limit(2)?.peek(noted).to_list()?)),
                &|_| Ok(String::new()),
                &|s| {
                    s.close();
                    Ok(text(&s.to_list()?))
                },
                &|s| {
                    let closing = s.peek(|x| {
                        note("", x);
                        s.close();
                        Ok(())
                    });
                    Ok(text(&closing.to_list()?))
                },
                &|s| Ok(text(&s.count()?) + &res(s.count())),
                &|s| {
                    let it = s.iterator();
                    let first = match it.has_next() {
                        true => rs(&it.next()?),
                        false => "none".into(),
                    };
                    s.close();
                    let has = call(|| Ok(text(&it.has_next())));
                    Ok(first + &has + &call(|| Ok(text(&it.next()?))))
                },
                &|s| {
                    let it = s.iterator();
                    s.close();
                    let has = call(|| Ok(text(&it.has_next())));
                    Ok(has + &call(|| Ok(text(&it.next()?))))
                },
            ];
            ends.map(|end| used(&folder, name, end)).concat()
        });
    }
    c.case("a file that changes", || {
        let mut b = String::new();
        let add = |text: &str| {
            let old = std::fs::read(folder.join("file")).unwrap();
            put("file", &[&old, text.as_bytes()].concat());
        };
        for before in ["a\nb", "", "a\nb\nccccccc"] {
            let again = || put("file", before.as_bytes());
            again();
            b += &used(&folder, "file", |s| {
                add("c\nd\n");
                Ok(text(&s.to_list()?))
            });
            again();
            b += &used(&folder, "file", |s| {
                put("file", b"a\nq");
                Ok(text(&s.to_list()?))
            });
            again();
            b += &used(&folder, "file", |s| {
                let adding = s.peek(|_| {
                    add("\nmore");
                    Ok(())
                });
                Ok(text(&adding.to_list()?))
            });
            again();
            b += &used(&folder, "file", |s| {
                std::fs::remove_file(folder.join("file")).unwrap();
                Ok(text(&s.to_list()?))
            });
        }
        b
    });
    c.case("a file that gets shorter while it is read", || {
        let read = |longer: bool| {
            put("file", "one\n".repeat(5000).as_bytes());
            used(&folder, "file", |s| {
                let it = s.iterator();
                it.next()?;
                put("file", b"o");
                let n = rest(&it)?;
                match longer {
                    true => put("file", "one\n".repeat(6250).as_bytes()),
                    false => s.close(),
                }
                Ok(format!("{n} {}", call(|| Ok(rest(&it)?.to_string()))))
            })
        };
        read(false) + &read(true)
    });
    put("long", "one\n".repeat(5000).as_bytes());
    c.case("a long file that is closed", || {
        let one = |x: JString| Ok(x.concat("1"));
        let a = || Stream::of([js("a")]);
        let ends: [&dyn Fn(&Lines) -> Got; 7] = [
            &|s| after(s, s),
            &|s| {
                let t = s.map(one);
                after(&t, &t)
            },
            &|s| after(&s.map(one), s),
            &|s| {
                let t = Stream::concat(&a(), s);
                after(&t, &t)
            },
            &|s| after(&Stream::concat(s, &a()), s),
            &|s| {
                let n = Cell::new(0);
                let closing = s.peek(|_| {
                    n.set(n.get() + 1);
                    s.close();
                    Ok(())
                });
                Ok(res(closing.count()) + &n.get().to_string())
            },
            &|_| {
                let r = files::new_buffered_reader(&folder.path("long"))?;
                let t = r.lines();
                after(&t, &t)
            },
        ];
        ends.map(|end| used(&folder, "long", end)).concat()
    });
    c.case("stages that are closed", || {
        let mut b = String::new();
        for name in ["lines", "long"] {
            for way in 0..12 {
                b += &used(&folder, name, |s| {
                    let a = || Stream::of([js("a")]);
                    let t = match way {
                        0..8 => s.skip(1)?,
                        8 | 9 => Stream::concat(s, &a()),
                        _ => Stream::concat(&a(), s),
                    };
                    let last = if way % 2 == 0 { t.clone() } else { t.limit(4)? };
                    let it = (way > 3).then(|| last.iterator());
                    if let (6 | 7, Some(it)) = (way, &it) {
                        it.has_next();
                    }
                    if way / 2 % 2 == 0 { s } else { &t }.close();
                    let Some(it) = it else {
                        return Ok(text(&last.to_list()?));
                    };
                    let first = call(|| Ok(rs(&it.next()?)));
                    s.close();
                    Ok(first + &call(|| Ok(rs(&it.next()?))))
                });
            }
        }
        b
    });
    c.case("a flatMap of files", || {
        used(&folder, "lines", |s| {
            let more = |x: JString| {
                let lines = files::lines(&folder.path("lines"))?;
                Ok(lines.peek(move |y| noted(x.concat(y))))
            };
            Ok(text(&s.flat_map(more).limit(6)?.to_list()?))
        })
    });
    let is_used = |end: fn(Stream<'static, i32>, Lines) -> Got| {
        used(&folder, "long", |s| {
            let it = s.iterator();
            it.next()?;
            let of = call(|| end(Stream::of([1]), s.clone()));
            Ok(of + &call(|| Ok(rest(&it)?.to_string())))
        })
    };
    c.case("a flatMap of a file that is read", || {
        is_used(|one, s| Ok(text(&one.flat_map(move |_| Ok(s.clone())).count()?)))
            + &is_used(|one, s| {
                let count = flat_mapping(move |_| Ok(s.clone()), &counting());
                Ok(text(&one.collect(&count)?))
            })
    });
    c.case("a flatMap closes what it is given", || {
        let s = || Stream::of([1, 2]);
        let flat = || s().flat_map(|_| Ok(closing()));
        let fails = |x: JString| List::of([x]).get(1);
        let failing = || Comparator::new(move |a: JString, _| Ok(fails(a)?.length()));
        let at = |x: i32| closing().map(move |y| List::of([y]).get(x));
        all([
            &|| Ok(text(&flat().to_list()?)),
            &|| Ok(text(&flat().limit(4)?.to_list()?)),
            &|| {
                let two = s().flat_map(|_| closing().limit(2));
                Ok(text(&two.sorted().to_list()?))
            },
            &|| {
                let none = s().flat_map(|_| closing().skip(9));
                Ok(text(&none.find_first()?))
            },
            &|| taken(&flat().iterator()),
            &|| Ok(text(&s().flat_map(move |x| Ok(at(x))).count()?)),
            &|| Ok(text(&flat().map(fails).to_list()?)),
            &|| Ok(text(&flat().sorted_by(&failing()).to_list()?)),
            &|| {
                let sorted = s().flat_map(move |_| Ok(closing().sorted_by(&failing())));
                Ok(text(&sorted.count()?))
            },
            &|| {
                let inner = |_| Ok(Stream::of([3, 4]).flat_map(|_| Ok(closing())));
                Ok(text(&s().flat_map(inner).count()?))
            },
            &|| {
                let lengths = |_| Ok(closing().map_to_int(|x| Ok(x.length())));
                Ok(text(&IntStream::of([1, 2]).flat_map(lengths).sum()?))
            },
            &|| {
                let twice = s().flat_map(|_| Ok(Stream::concat(&closing(), &closing())));
                Ok(text(&twice.any_match(|x| Ok(x == "b"))?))
            },
            &|| {
                Ok(text(
                    &s().collect(&flat_mapping(|_| Ok(closing()), &to_list()))?,
                ))
            },
            &|| {
                Ok(text(
                    &s().collect(&flat_mapping(move |x| Ok(at(x)), &to_list()))?,
                ))
            },
        ])
    });
    c.case("lines that end where the room ends", || {
        let mut b = String::new();
        for n in 8190..8194 {
            for end in ["\n", "\r", "\r\n", "\r\r\n"] {
                put(
                    "room",
                    ["x".repeat(n).as_str(), end, "y"].concat().as_bytes(),
                );
                b += &used(&folder, "room", |s| {
                    Ok(text(&s.map(|x| Ok(x.length())).to_list()?))
                });
            }
        }
        b
    });
    c.report();
}

/// What has one file open twice can share the place where it reads: so does
/// `/dev/stdin` with standard input on macOS. The JDK says where it reads.
#[test]
fn the_lines_of_a_file_have_a_place_of_their_own() {
    let folder = Folder::new("place");
    std::fs::write(folder.join("file"), "one\ntwo\n").unwrap();
    let mut file = File::open(folder.join("file")).unwrap();
    file.read_exact(&mut [0; 5]).unwrap();
    let part = |length| for_tests::part(file.try_clone().unwrap(), length);
    let (whole, cut) = (part(8), part(6));
    let first = [whole.read().unwrap(), cut.read().unwrap()];
    assert_eq!(first, [i32::from(b'o'); 2]);
    let rest = |from: &jvm::InputStream| {
        let bytes = from.read_all_bytes().unwrap().to_vec();
        String::from_utf8(bytes.iter().map(|b| *b as u8).collect()).unwrap()
    };
    assert_eq!([rest(&whole), rest(&cut)], ["ne\ntwo\n", "ne\ntw"]);
    assert_eq!(whole.read().unwrap(), -1);
    let open = Path::of(format!("/dev/fd/{}", file.as_raw_fd()), &[]).unwrap();
    for _ in 0..2 {
        assert_eq!(
            text(&files::lines(&open).unwrap().to_list().unwrap()),
            "[one, two]"
        );
    }
    assert_eq!(file.stream_position().unwrap(), 5);
    // A pipe has no place. macOS says how much is in it, as of a file.
    let (from, mut to): (_, PipeWriter) = std::io::pipe().unwrap();
    to.write_all(b"one\n").unwrap();
    let from = for_tests::part(OwnedFd::from(from).into(), 4);
    assert_eq!(res(from.read()), "!java.io.IOException: Illegal seek");
}

// ----------------------------------------------------- random programs

fn hash_of(h: i32, x: i32) -> i32 {
    h.wrapping_mul(31).wrapping_add(x)
}

fn some(r: &mut Rng) -> i32 {
    below(r, 5) * pick(r, &[1, 1, 3, 700])
}

fn end(r: &mut Rng, s: &Lines, n: &Cell<i32>) -> Got {
    let k = some(r);
    let short = |x: JString| Ok(js(&brief(&x)));
    Ok(match below(r, 8) {
        0 => text(&s.count()?),
        1 => {
            let hashes = s.map_to_int(|x| Ok(x.hash_code()));
            text(&hashes.reduce(0, |a, b| Ok(hash_of(a, b)))?)
        }
        2 => text(&s.limit(k.into())?.count()?),
        3 => text(&s.skip(k.into())?.find_first()?.map(short)?),
        4 => text(&s.any_match(|x| Ok(x.length() > 1000))?),
        5 => {
            let some = s.map(short).limit(k.into())?.skip((k / 2).into())?;
            text(&some.limit(3)?.to_list()?)
        }
        _ => {
            let it = s.iterator();
            let mut left = k;
            while left > 0 && it.has_next() {
                it.next()?;
                left -= 1;
            }
            let had = format!("{left} {} ", n.get());
            s.close();
            had + &call(|| {
                let mut h = 0;
                while it.has_next() {
                    h = hash_of(h, it.next()?.hash_code());
                }
                Ok(h.to_string())
            })
        }
    })
}

fn lines_run(folder: &Folder, r: &mut Rng, d: &mut Digest) {
    let mut all = Vec::new();
    let wrong = if below(r, 3) == 0 { 12 } else { 1000 };
    for _ in 0..below(r, 12) {
        let parts = [
            "a",
            "line\n",
            "\n",
            "\r\n",
            "\r",
            "\u{AC00}\u{B098}\n",
            "\u{1F600}",
            " 12 ",
            "x y\r\n",
            "\u{E9}",
        ];
        let part = pick(r, &parts);
        let times = match below(r, 6) {
            0 => pick(r, &[300, 1024, 2731, 4096]),
            _ => 1,
        };
        all.extend(part.repeat(times).bytes());
        if below(r, wrong) == 0 {
            let bad: &[&[u8]] = &[&[0xFF], &[0xE0, 65], &[0xF0, 0x9F], &[0xED, 0xA0, 0x80]];
            all.extend(pick(r, bad));
        }
    }
    std::fs::write(folder.join("lines"), &all).unwrap();
    let path = folder.path("lines");
    // As the JDK reads it: a FileReader has U+FFFD for what is wrong.
    let whole = InputStreamReader::new(jvm::for_tests::input(std::io::Cursor::new(all)));
    let whole = {
        let (mut units, to) = (Vec::new(), jvm::Array::<u16>::new(8192).unwrap());
        while let n @ 1.. = whole.read_into(&to).unwrap() {
            units.extend_from_slice(&to.to_vec()[..n as usize]);
        }
        JString::from_units(&units)
    };
    let n = Rc::new(Cell::new(0));
    let counted = |s: Lines| {
        let n = n.clone();
        s.peek(move |_| {
            n.set(n.get() + 1);
            Ok(())
        })
    };
    let (kind, size) = (below(r, 6), pick(r, &[1, 2, 7, 8192]));
    let got = call(|| {
        if kind < 2 {
            let s = match kind {
                0 => whole.lines(),
                _ => files::lines(&path)?,
            };
            return end(r, &counted(s), &n);
        }
        if kind > 3 {
            let s = match kind {
                4 => whole.chars(),
                _ => whole.code_points(),
            };
            let at = n.clone();
            let s = s.peek(move |_| {
                at.set(at.get() + 1);
                Ok(())
            });
            let k = i64::from(some(r));
            return Ok(match below(r, 5) {
                0 => text(&s.count()?),
                1 => text(&s.reduce(0, |a, b| Ok(hash_of(a, b)))?),
                2 => text(&s.limit(k)?.count()?),
                3 => text(&s.skip(k)?.find_first()?),
                _ => {
                    let others = s.filter(|x| Ok(x != 'a' as i32));
                    text(&others.distinct().boxed().to_list()?)
                }
            });
        }
        let from = match kind {
            2 => files::new_buffered_reader(&path)?,
            _ => BufferedReader::with_size(StringReader::new(&whole), size)?,
        };
        let mut b = String::new();
        for _ in 0..3 {
            b += &call(|| end(r, &counted(from.lines()), &n));
            b += &call(|| Ok(brief(&jvm::string_of(&from.read_line()?))));
        }
        Ok(b)
    });
    d.add(&format!("{kind}{got}@{}", n.get()));
}

#[test]
fn random_lines_match_the_jdk() {
    let folder = Folder::new("random-lines");
    sweep(LINES_SWEEP, |r, d| lines_run(&folder, r, d));
}
