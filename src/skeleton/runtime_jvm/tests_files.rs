//! The writers, `File`, `Path` and `Files` against JDK 25: the programs of
//! `JvmFiles.java`, which wrote `expected_files.rs`.

use std::cell::Cell;
use std::io::Write as _;

use super::io::{
    HIGH, LOW, NewFolder, Sink, below, brief, brief_bytes, caught, half, own_folder, pick,
    run_again, runs, units,
};
use super::{Cases, Digest, Fails, Rng, js, jvm, res, rs};
use jvm::StandardOpenOption::{self, *};
use jvm::{
    Array, BufferedReader, BufferedWriter, File, FileInputStream, FileOutputStream, FileReader,
    FileWriter, InputStream, InputStreamReader, JString, Object, OutputStreamWriter, Path,
    PrintStream, PrintWriter, Reader, Scanner, StringWriter, Throwable, Value, Writer, files,
    for_tests,
};

include!("expected_files.rs");

/// A folder for one test, which is `~` in the table.
pub(super) struct Folder {
    all: NewFolder,
    /// Whether there is a link to itself.
    with_loop: Cell<bool>,
}

impl std::ops::Deref for Folder {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.all.0
    }
}

impl Folder {
    pub(super) fn new(name: &str) -> Folder {
        jvm::seal_mode_caps(None, None);
        Folder {
            all: NewFolder::new(name),
            with_loop: Cell::new(false),
        }
    }

    pub(super) fn name(&self) -> &str {
        self.to_str().unwrap()
    }

    pub(super) fn path(&self, name: &str) -> Path {
        Path::of(self.name(), &[name.into()]).unwrap()
    }

    fn file(&self, name: &str) -> File {
        File::new(js(&format!("{}/{name}", self.name())))
    }

    /// Without the name of the folder.
    fn shown<T: Value>(&self, result: Result<T, Throwable>) -> String {
        shown(result).replace(self.name(), "~")
    }

    /// Makes the files that the cases begin with.
    fn again(&self) {
        use std::os::unix::fs::symlink;
        std::fs::remove_dir_all(&**self).unwrap();
        own_folder(self).unwrap();
        std::fs::write(self.join("ok"), "a\nb\r\nc\rd").unwrap();
        std::fs::create_dir(self.join("dir")).unwrap();
        for (name, to) in [("link", "ok"), ("broken", "nothing"), ("dirlink", "dir")] {
            symlink(self.join(to), self.join(name)).unwrap();
        }
        if self.with_loop.get() {
            symlink(self.join("loop"), self.join("loop")).unwrap();
        }
    }
}

/// What a call gave: `=value`, or `!class: message`.
fn shown<T: Value>(result: Result<T, Throwable>) -> String {
    match result {
        Ok(value) => format!("={}", rs(&jvm::string_of(&value))),
        Err(e) => format!("!{}", rs(&e.to_jstring())),
    }
}

/// The exception, or a dot.
fn tried(body: impl FnOnce() -> Result<(), Throwable>) -> String {
    match jvm::attempt(body) {
        Ok(()) => ".".into(),
        Err(e) => format!("!{}", rs(&e.to_jstring())),
    }
}

/// What is in the folder: the names, with `/` for a folder, and texts.
fn tree(folder: &std::path::Path) -> String {
    fn walk(folder: &std::path::Path, before: &str, all: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let (entry, name) = entry.map(|e| (e.path(), e.file_name())).unwrap();
            let name = format!("{before}{}", name.to_str().unwrap());
            let what = std::fs::symlink_metadata(&entry).unwrap();
            let shown = if what.is_symlink() {
                "@".into()
            } else if what.is_dir() {
                walk(&entry, &format!("{name}/"), all);
                "/".into()
            } else {
                format!("={}", brief_bytes(&std::fs::read(&entry).unwrap()))
            };
            all.push((name, shown));
        }
    }
    let mut all = Vec::new();
    walk(folder, "", &mut all);
    // As paths, by the byte: `/` comes before the letters.
    all.sort();
    all.iter()
        .map(|(name, what)| format!(" {name}{what}"))
        .collect()
}

fn text(chars: &[u16]) -> JString {
    JString::from_units(chars)
}

// ------------------------------------------------------------- writing

/// Long enough now and then to fill the buffers.
fn written(r: &mut Rng) -> JString {
    // Java works out every argument of `pick` first.
    let parts = [
        js("a"),
        js("\n"),
        js("b c"),
        js("\u{E9}"),
        js("\u{AC00}"),
        js("\u{1F600}"),
        text(&[HIGH]),
        text(&[LOW]),
        units(r),
    ];
    let part = &parts[below(r, 9)];
    if r.below(3) > 0 {
        return part.clone();
    }
    let times = [2, 60, 170, 171, 512, 1500, 2730, 2731, 8191, 8192, 9000];
    part.repeat(pick(r, &times)).unwrap()
}

fn write_run(r: &mut Rng, d: &mut Digest) {
    let sink = Sink::default();
    let out = for_tests::output(sink.clone());
    let kept = StringWriter::new();
    let (kind, size) = (r.below(10), pick(r, &[1, 2, 7, 600, 8192, 9000]));
    let encoder = || OutputStreamWriter::new(out.clone());
    let sized = |to: Writer| BufferedWriter::with_size(to, size).unwrap();
    let (mut b, mut p) = (None, None);
    let w: Writer = match kind {
        0 => encoder(),
        1 => b.insert(BufferedWriter::new(encoder())).clone().into(),
        2 => b.insert(sized(encoder())).clone().into(),
        3 => p.insert(PrintWriter::new(out.clone())).clone().into(),
        4 => p
            .insert(PrintWriter::with_flush(out.clone(), true))
            .clone()
            .into(),
        5 => p.insert(PrintWriter::new(encoder())).clone().into(),
        6 => p
            .insert(PrintWriter::with_flush(sized(encoder()), true))
            .clone()
            .into(),
        7 => {
            let strict = for_tests::strict_writer(out.clone().into());
            b.insert(sized(strict)).clone().into()
        }
        8 => p.insert(PrintWriter::new(kept.clone())).clone().into(),
        _ => b
            .insert(sized(PrintWriter::new(kept.clone()).into()))
            .clone()
            .into(),
    };
    for _ in 0..20 {
        let (before, op) = (sink.len(), r.below(18));
        let got = jvm::attempt(|| {
            match op {
                0..=2 => w.write_text(written(r))?,
                3 => w.write(pick(r, &[65, 10, 0x1AC00, 0xD83D, 0xDE00]))?,
                4 => w.write_chars(&written(r).to_char_array())?,
                5 => {
                    let s = written(r);
                    let mut near = || r.below(s.length() as u64 + 3) as i32 - 1;
                    let (from, length) = (near(), near());
                    w.write_part(s, from, length)?;
                }
                6 => _ = w.append(&written(r))?.append(&None::<JString>)?,
                7 => _ = w.append(&pick(r, &[0x61, HIGH, LOW]))?,
                8 => w.flush()?,
                9 => {
                    if let Some(b) = &b {
                        b.new_line()?;
                    }
                    if let Some(p) = &p {
                        p.println("");
                    }
                }
                10 => out.print(&units(r)),
                11 => {
                    if let Some(p) = &p {
                        p.print(&written(r));
                    }
                }
                12 => {
                    if let Some(p) = &p {
                        match r.below(6) {
                            0 => p.println(&1.5),
                            1 => p.println(&0x63_u16),
                            2 => p.println("text"),
                            3 => p.println(&None::<JString>),
                            4 => p.println(&12_i64),
                            _ => p.println(&HIGH),
                        }
                    }
                }
                13 => {
                    if let Some(p) = &p {
                        p.println_chars(&units(r).to_char_array());
                    }
                }
                14 => {
                    let (s, i) = (written(r), r.below(1000) as i32);
                    if let Some(p) = &p {
                        let formats = ["%s|%d%n", "%2$5d%1$s%%", "a%1$s%2$-9d%2$x", "%s%x%s"];
                        p.printf(pick(r, &formats), &jvm::values!(s, i))?;
                    }
                }
                15 => {
                    if let Some(p) = &p {
                        return Ok(jvm::string_of(&p.check_error()));
                    }
                }
                16 => {
                    let bytes = written(r).to_string().into_bytes();
                    let bytes = Array::of(bytes.into_iter().map(|b| b as i8));
                    let from = r.below(4) as i32 - 1;
                    let length = r.below(bytes.length() as u64 + 3) as i32 - 1;
                    out.write_part(&bytes, from, length)?;
                }
                _ => {
                    if r.below(8) == 0 {
                        w.close()?;
                    }
                }
            }
            Ok("".into())
        });
        let new = brief(&sink.from(before).as_str().into());
        let (got, all, kept) = (shown(got), sink.len(), kept.to_jstring().length());
        d.add(&format!("{kind} {size} {op}{got}@{all}{new}{kept}"));
    }
    d.add(&brief(&kept.to_jstring()));
}

#[test]
fn writers_match_the_jdk() {
    runs(WRITE_SWEEP, write_run);
}

fn screen() -> PrintStream {
    for_tests::output(Sink::default())
}

fn strict(to: PrintStream) -> BufferedWriter {
    BufferedWriter::new(for_tests::strict_writer(to.into()))
}

fn bytes(bytes: impl IntoIterator<Item = u8>) -> Array<i8> {
    Array::of(bytes.into_iter().map(|b| b as i8))
}

#[test]
fn writers_do_as_in_the_jdk() {
    let folder = Folder::new("writers");
    let mut c = Cases::of(WRITER_CASES);
    let none: Option<Array<u16>> = None;
    c.case("a StringWriter", || {
        let w = StringWriter::new();
        w.write_text("a");
        w.write_part("bcd", 1, 1).unwrap();
        w.write(0x10041);
        w.append(&None::<JString>).append(&0x63_u16);
        w.append(&jvm::StringBuilder::from_text("de"));
        w.flush();
        let before = w.to_jstring();
        w.close().unwrap();
        w.write_text("f");
        w.write_chars(&Array::of([0x78, HIGH])).unwrap();
        format!("{before}{}", shown(Ok(w)))
    });
    c.case("a closed writer", || {
        let kept = StringWriter::new;
        let all: [Writer; 4] = [
            OutputStreamWriter::new(screen()),
            BufferedWriter::new(kept()).into(),
            BufferedWriter::new(OutputStreamWriter::new(screen())).into(),
            PrintWriter::new(kept()).into(),
        ];
        let mut b = String::new();
        for w in all {
            b += &shown(w.close().and_then(|()| w.close()).map(|()| "|".to_string()));
            b += &tried(|| w.write_text("a"));
            b += &tried(|| w.write_part("abc", 4, 1));
            b += &tried(|| w.write_part("abc", 1, -1));
            b += &tried(|| w.write(0x63));
            b += &tried(|| w.write_chars(&Array::of([])));
            b += &tried(|| w.flush());
            b += &tried(|| w.append("x").map(|_| ()));
        }
        b
    });
    c.case("closed below", || {
        let mut b = String::new();
        for i in 0..4 {
            let below = OutputStreamWriter::new(screen());
            let p = PrintWriter::new(below.clone());
            let w: Writer = match i {
                3 => p.clone().into(),
                _ => BufferedWriter::with_size(below.clone(), 4).unwrap().into(),
            };
            b += &tried(|| {
                w.write_text("abc")?;
                below.close()?;
                match i {
                    0 => w.flush()?,
                    1 => w.write_text("defg")?,
                    _ => {}
                }
                w.close()
            });
            b += &tried(|| w.close());
            if i == 3 {
                b += &p.check_error().to_string();
            }
        }
        b
    });
    c.case("ranges", || {
        let mut b = String::new();
        let ranges = [
            (0, 3),
            (1, 3),
            (-1, 1),
            (0, -1),
            (4, 0),
            (3, 0),
            (i32::MAX, 1),
            (2, 9000),
        ];
        for (from, length) in ranges {
            b += &format!("\n{from} {length}");
            let kept = StringWriter::new;
            let all: [Writer; 6] = [
                OutputStreamWriter::new(screen()),
                BufferedWriter::new(kept()).into(),
                BufferedWriter::with_size(kept(), 2).unwrap().into(),
                kept().into(),
                PrintWriter::new(kept()).into(),
                PrintWriter::new(screen()).into(),
            ];
            for w in all {
                b += &tried(|| w.write_part("abc", from, length));
            }
        }
        b
    });
    c.case("the size of a buffer", || {
        let made = |size| shown(BufferedWriter::with_size(StringWriter::new(), size));
        made(0) + &made(-1)
    });
    c.case("two exceptions of a close", || {
        let w = strict(screen());
        w.write_text(half("a")).unwrap();
        w.flush().unwrap();
        w.write_text("b").unwrap();
        let e = w.close().unwrap_err();
        let suppressed = jvm::arrays::to_string(&e.get_suppressed());
        format!("{}{suppressed}", e.to_jstring())
    });
    c.case("a PrintWriter prints", || {
        let kept = StringWriter::new();
        let w = PrintWriter::new(kept.clone());
        w.print(&true);
        w.print(&0x63_u16);
        w.print(&1);
        w.print(&2_i64);
        w.print(&1.5_f32);
        w.print(&2.0);
        w.print_chars(&Array::of([0x78, 0x79]));
        w.print("s");
        w.print(&None::<JString>);
        w.print(&jvm::List::of([1]));
        w.println("");
        w.println(&false);
        w.println(&0x64_u16);
        w.println(&-1);
        w.println_chars(&Array::of([0x7A]));
        w.println(&None::<JString>);
        w.printf("%5.2f|%s%n", &jvm::values!(1.005, None::<JString>))
            .unwrap();
        w.printf("%d", &jvm::values!(7)).unwrap();
        w.append(&0x65_u16).append("f").append(&None::<JString>);
        w.write_part("abc", 1, 1).unwrap();
        w.write_chars(&Array::of([0x67]));
        w.write_text("h");
        w.write(0x10069);
        let before = kept.to_jstring();
        let failed = w.printf("k%d%s%d", &jvm::values!(1, "b", "c"));
        let failed = res(failed.map(|()| ""));
        format!("{before}{failed}{}", kept.to_jstring().length())
    });
    c.case("no array of char for a PrintWriter", || {
        let made = || PrintWriter::new(StringWriter::new());
        let (open, closed) = (made(), made());
        closed.close();
        [
            res(caught(|| open.print_chars(&none))),
            res(caught(|| open.println_chars(&none))),
            res(caught(|| closed.println_chars(&none))),
        ]
        .concat()
    });
    c.case("what a PrintWriter says about errors", || {
        let made = || PrintWriter::new(StringWriter::new());
        let mut b = String::new();
        let mut said = |errors: &[bool], end: &str| {
            errors.iter().for_each(|e| b += &e.to_string());
            b += end;
        };
        let w = made();
        let first = w.check_error();
        w.close();
        let second = w.check_error();
        w.flush();
        said(&[first, second, w.check_error()], "|");
        let below = made();
        let above = PrintWriter::new(below.clone());
        above.close();
        above.print("x");
        said(&[above.check_error(), below.check_error()], "|");
        let below = made();
        let above = PrintWriter::new(below.clone());
        below.close();
        said(&[above.check_error(), below.check_error()], "|");
        for i in 0..3 {
            let p = screen();
            let over = match i {
                1 => PrintWriter::new(OutputStreamWriter::new(p.clone())),
                _ => PrintWriter::new(p.clone()),
            };
            match i {
                2 => over.close(),
                _ => p.close(),
            }
            over.print("x");
            said(&[over.check_error(), p.check_error()], "");
        }
        w.printf("%d", &jvm::values!("x")).unwrap();
        said(&[], "|");
        said(&[w.check_error()], "");
        b
    });
    c.case("the bytes of a PrintStream", || {
        let mut b = String::new();
        for n in [2, 200] {
            let ranges = [
                (1, 5),
                (-1, 1),
                (0, -1),
                (n + 1, 0),
                (0, n + 1),
                (n, 0),
                (-1, 128),
                (0, 300),
                (i32::MAX, 1),
                (-1, 0),
                (-1, -1),
                (1, 1),
            ];
            for (from, length) in ranges {
                let sink = Sink::default();
                let out = for_tests::output(sink.clone());
                out.write(0x61);
                let some = Array::new(n).unwrap();
                b += "\n";
                b += &tried(|| out.write_part(&some, from, length));
                b += &sink.len().to_string();
            }
        }
        let closed = screen();
        closed.close();
        let some = Array::new(2).unwrap();
        b += &tried(|| closed.write_bytes(&some));
        b += &tried(|| closed.write_part(&some, 0, 9));
        b + &closed.check_error().to_string()
    });
    c.case("the bytes of a file", || {
        let name = folder.file("bytes");
        let o = FileOutputStream::rt_open(&name).unwrap();
        o.write(256 + 65).unwrap();
        o.write_bytes(&bytes([66, 67])).unwrap();
        o.write_part(&bytes([1, 68, 69, 2]), 1, 2).unwrap();
        o.flush().unwrap();
        let mut b = format!("={}", files::read_string(&name.to_path()).unwrap());
        let some = |n| Array::new(n).unwrap();
        for (from, length) in [(1, 3), (-1, 1), (0, -1), (4, 0), (3, 0)] {
            b += &tried(|| o.write_part(&some(3), from, length));
        }
        o.close().unwrap();
        b += &tried(|| o.write(1));
        b += &tried(|| o.write_bytes(&some(0)));
        b += &tried(|| o.write_bytes(&some(1)));
        b += &tried(|| o.write_part(&some(1), 0, 2));
        b += &tried(|| o.flush());
        b += &tried(|| o.close());
        b += &tried(|| {
            let w = OutputStreamWriter::new(o.clone());
            w.write_text("a")?;
            w.close()
        });
        let from = FileInputStream::open(&name).unwrap();
        let some = some(3);
        b += &format!("={} ", from.read().unwrap());
        b += &from.read_into(&some).unwrap().to_string();
        b += &jvm::arrays::to_string(&some).to_string();
        b += &from.read_into(&Array::of([])).unwrap().to_string();
        b += &jvm::arrays::to_string(&from.read_all_bytes().unwrap()).to_string();
        b += &from.read().unwrap().to_string();
        b += &from.read_into(&some).unwrap().to_string();
        from.close().unwrap();
        from.close().unwrap();
        b += &shown(from.read());
        b += &shown(from.read_into(&some));
        b += &shown(from.read_into(&Array::of([])));
        b += &res(from.read_all_bytes().map(|_| ""));
        b += &shown(InputStreamReader::new(from).read());
        let unread = FileInputStream::open(&name).unwrap();
        unread.close().unwrap();
        b + &res(unread.read_all_bytes().map(|_| ""))
    });
    c.report();
}

/// What JDK 25 said of a folder that nobody may look into.
#[test]
fn a_locked_folder_is_not_taken_for_a_missing_one() {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new("locked");
    let locked = folder.join("locked");
    std::fs::create_dir_all(locked.join("in")).unwrap();
    std::fs::set_permissions(&locked, Permissions::from_mode(0o000)).unwrap();
    // The superuser may look into every folder.
    let is_locked = std::fs::read_dir(&locked).is_err();
    let made = ["locked", "locked/in", "locked/new", "locked/new/x/y"].map(|name| {
        let path = folder.path(name);
        let is = [files::exists(&path), files::not_exists(&path)];
        format!(
            "{is:?} {}",
            folder.shown(files::rt_create_directories(&path))
        )
    });
    std::fs::set_permissions(&locked, Permissions::from_mode(0o700)).unwrap();
    if is_locked {
        let refused = "[false, false] !java.nio.file.AccessDeniedException: ~/locked/";
        assert_eq!(
            made,
            [
                "[true, false] =~/locked".to_string(),
                format!("{refused}in"),
                format!("{refused}new"),
                format!("{refused}new/x"),
            ]
        );
    }
}

// ------------------------------------------------------------- reading

/// An array of the JDK has no more than `Integer.MAX_VALUE` elements, and
/// `length()` of a longer one would be negative here. The limits are looked
/// at with the numbers alone, and each way to read a whole file with little
/// room.
#[test]
fn more_bytes_than_an_array_holds_are_refused() {
    let most = i32::MAX as u64;
    let too_large = "!java.lang.OutOfMemoryError: Required array size too large";
    let grown = "!java.lang.OutOfMemoryError: Required array length 2147483647 + 1 is too large";
    for (bytes, want) in [
        (0, ["="; 3]),
        (most - 8, ["="; 3]),
        (most - 7, ["=", too_large, "="]),
        (most, ["=", too_large, "="]),
        (most + 1, [too_large, too_large, grown]),
        (1 << 40, [too_large, too_large, grown]),
    ] {
        let got = for_tests::check_length(bytes).map(|r| res(r.map(|()| "")));
        assert_eq!(got, want, "{bytes}");
    }

    let folder = Folder::new("room");
    std::fs::write(folder.join("five"), "12345").unwrap();
    let (name, path) = (folder.file("five"), folder.path("five"));
    let whole = |room| res(for_tests::file_length(&path, [room, 0]).map(|n| n.to_string()));
    assert_eq!([whole(5), whole(4)], ["=5", too_large]);
    let rest = |from: &InputStream, room| {
        let rest = for_tests::rest(from, room);
        folder.shown(rest.map(|bytes| bytes.length()))
    };
    let open = || FileInputStream::open(&name).unwrap();
    assert_eq!(rest(&open(), [5, 0]), "=5");
    let from = open();
    let sizes = |sizes: &str| format!("{too_large} for ~/five: {sizes}");
    assert_eq!(rest(&from, [4, 9]), sizes("5 = 5 - 0"));
    // It has read nothing by then.
    assert_eq!(from.read().unwrap(), 0x31);
    assert_eq!(rest(&from, [3, 9]), sizes("4 = 5 - 1"));
    assert_eq!(rest(&from, [4, 0]), "=4");
    let ways: [fn(&'static [u8]) -> InputStream; 2] = [
        |all| for_tests::input(all),
        |all| for_tests::piped_input(all),
    ];
    for system in ways {
        assert_eq!(rest(&system(b"12345"), [0, 5]), "=5");
        assert_eq!(rest(&system(b"12345"), [9, 4]), too_large);
    }
}

fn read_run(folder: &Folder, r: &mut Rng, d: &mut Digest) {
    let mut all = Vec::new();
    // Most files have nothing wrong in them.
    let wrong = if r.below(3) == 0 { 12 } else { 1000 };
    for _ in 0..r.below(12) {
        let parts = [
            "a",
            "line",
            "\n",
            "\r\n",
            "\r",
            "\u{AC00}\u{B098}",
            "\u{1F600}",
            " 12 ",
            "x y\n",
        ];
        let part = pick(r, &parts);
        let times = match r.below(8) {
            0 => pick(r, &[300, 1024, 2731, 4096]),
            _ => 1,
        };
        all.extend(part.repeat(times).bytes());
        if r.below(wrong) == 0 {
            let bad: &[&[u8]] = &[&[0xFF], &[0xE0, 65], &[0xF0, 0x9F], &[0xED, 0xA0, 0x80]];
            all.extend(pick(r, bad));
        }
    }
    let (name, path) = (folder.file("read"), folder.path("read"));
    std::fs::write(folder.join("read"), &all).unwrap();
    let whole = files::read_string(&path).map(|s| js(&brief(&s)));
    let lines = files::read_all_lines(&path).map(|lines| lines.size());
    let bytes = files::read_all_bytes(&path).map(|bytes| bytes.length());
    let (whole, lines, bytes) = (shown(whole), shown(lines), shown(bytes));
    d.add(&format!("{}{whole}{lines}{bytes}", all.len()));
    let kind = r.below(6);
    if kind < 3 {
        let mut buffered = None;
        let from: Reader = match kind {
            0 => buffered
                .insert(files::new_buffered_reader(&path).unwrap())
                .clone()
                .into(),
            1 => {
                let below = FileReader::open(&name).unwrap();
                buffered.insert(BufferedReader::new(below)).clone().into()
            }
            _ => FileReader::open(name.get_path()).unwrap(),
        };
        for _ in 0..12 {
            let op = r.below(5);
            let got = match op {
                0 => shown(from.read()),
                1 => {
                    let chars = Array::new(pick(r, &[0, 1, 5, 3000, 9000])).unwrap();
                    let n = from.read_into(&chars);
                    let chars = brief(&JString::from_char_array(&chars));
                    shown(n.map(|n| js(&format!("{n}{chars}"))))
                }
                2 if kind == 2 => "=".into(),
                2 => shown(from.ready()),
                _ => match &buffered {
                    None => "=".into(),
                    Some(from) => shown(from.read_line().map(|line| match line {
                        None => js("null"),
                        Some(line) => js("=").concat(js(&brief(&line))),
                    })),
                },
            };
            d.add(&format!("{kind} {op}{got}"));
        }
        from.close().unwrap();
        d.add(match kind {
            2 => "=FileReader",
            _ => "=BufferedReader",
        });
        return;
    }
    let from = match kind {
        3 => Scanner::from_file(&name),
        _ => Scanner::from_file(&path),
    };
    let from = from.unwrap();
    for _ in 0..12 {
        let op = r.below(4);
        let got = match op {
            0 => shown(Ok(from.has_next_line())),
            1 => shown(from.next_line().map(|line| js(&brief(&line)))),
            2 => shown(Ok(from.has_next_int())),
            _ => shown(from.next().map(|token| js(&brief(&token)))),
        };
        d.add(&format!("{kind} {op}{got}"));
    }
    from.close();
    d.add("=Scanner");
}

#[test]
fn files_are_read_as_by_the_jdk() {
    let folder = Folder::new("read");
    let (start, times, want) = READ_SWEEP;
    let (mut r, mut d) = (Rng(start), Digest::new());
    for _ in 0..times {
        read_run(&folder, &mut r, &mut d);
    }
    assert_eq!(d.0, want, "JVM_TRACE=1 prints the lines");
}

// --------------------------------------------------------------- paths

fn path_text(r: &mut Rng) -> JString {
    let mut b = JString::default();
    for _ in 0..r.below(7) {
        let parts = [
            "/",
            "/",
            "a",
            "b",
            "a",
            "..",
            ".",
            "/",
            "ab",
            "\u{AC00}",
            "\u{1F600}",
            "/..",
            "/",
        ];
        b = b.concat(pick(r, &parts));
    }
    if r.below(60) == 0 {
        let parts = [&[0][..], &[HIGH], &[LOW, 0x61], &[0, HIGH]];
        b = b.concat(text(pick(r, &parts)));
    }
    b
}

fn path_run(r: &mut Rng, d: &mut Digest) {
    let (a, b, c) = (path_text(r), path_text(r), path_text(r));
    let i = r.below(5) as i32 - 1;
    let (f, g) = (File::new(&a), File::new(&b));
    let same = format!("{}{}", f.equals(&g), f.compare_to(&g).unwrap());
    let shown_path = |f: &File| rs(&f.to_jstring());
    let parts = [
        rs(&a),
        rs(&b),
        rs(&c),
        shown_path(&f),
        rs(&f.get_name()),
        rs(&jvm::string_of(&f.get_parent())),
        f.hash_code().to_string(),
        same,
        shown_path(&File::within(&a, &b)),
        shown_path(&File::within(&f, &c)),
    ];
    let to_path = shown(jvm::attempt(|| Ok(f.to_path())));
    let of = shown(Path::of(&a, &[b.clone(), c.clone()]));
    d.add(&format!("{}{to_path}{of}", parts.join("|")));
    let paths = (
        Path::of(&a, std::slice::from_ref(&b)),
        Path::of(&a, &[]),
        Path::of(&b, &[]),
    );
    let (Ok(_), Ok(p), Ok(q)) = paths else {
        let c = Path::of(&c, &[]);
        let with = |f: &dyn Fn(Path) -> String| match &c {
            Ok(c) => f(c.clone()),
            Err(_) => shown(c.clone()),
        };
        d.add(
            &[
                with(&|c| shown(c.resolve(&a))),
                with(&|c| shown(c.starts_with(&a))),
                with(&|c| shown(c.ends_with(&b))),
            ]
            .concat(),
        );
        return;
    };
    let some = |p: Option<Path>| rs(&jvm::string_of(&p));
    let one = |p: Path| rs(&p.to_jstring());
    d.add(&format!(
        "{}|{}|{}|{}{}{}|{}{}|{}|{}{}|{}|{}{}{}{}{}{}",
        one(p.clone()),
        some(p.get_file_name()),
        some(p.get_parent()),
        p.get_name_count(),
        shown(p.get_name(i)),
        one(p.normalize()),
        p.is_absolute(),
        shown_path(&p.to_file()),
        p.hash_code(),
        p.equals(&q),
        p.compare_to(&q).unwrap(),
        one(p.resolve(&b).unwrap()),
        one(p.resolve_path(&q)),
        shown(p.relativize(&q)),
        p.starts_with(&b).unwrap(),
        p.starts_with_path(&q),
        p.ends_with(&b).unwrap(),
        p.ends_with_path(&q),
    ));
}

#[test]
fn paths_match_the_jdk() {
    runs(PATH_SWEEP, path_run);
}

/// `for`, `forEach` and `iterator()`.
#[test]
fn a_path_is_gone_through_name_by_name() {
    let mut c = Cases::of(NAME_CASES);
    for (name, _) in NAME_CASES {
        c.case(name, || {
            let p = Path::of(*name, &[]).unwrap();
            let one = |q: &Path| rs(&q.to_jstring());
            let mut b = String::new();
            for q in &p {
                b += &format!("{}{}{} ", one(&q), q.is_absolute(), q.get_name_count());
            }
            let done = p.for_each(|q| {
                b += &format!("{};", one(&q));
                match one(&q) == "b" {
                    true => Err(Throwable::new("java.lang.IllegalStateException", "b")),
                    false => Ok(()),
                }
            });
            b += &shown(done.map(|()| js("all")));
            let (it, other) = (p.iterator(), p.iterator());
            while it.has_next() {
                b += &shown(it.next());
            }
            b += &shown(it.next());
            b += &shown(it.remove().map(|()| js("")));
            b + &format!(
                "{}{}{}",
                other.has_next(),
                it.same(&other),
                it.same(&it.clone())
            )
        });
    }
    c.report();
}

// ------------------------------------------------------- opening files

#[test]
fn files_are_opened_as_the_options_say() {
    let folder = Folder::new("options");
    let mut c = Cases::of(OPTION_CASES);
    let all = [Read, Write, Append, TruncateExisting, Create, CreateNew];
    let (real, path) = (folder.join("options"), folder.path("options"));
    for there in [true, false] {
        let name = if there {
            "a file that is there"
        } else {
            "a new file"
        };
        c.case(name, || {
            let mut b = String::new();
            for m in 0..64 {
                let chosen = (0..6).filter(|i| m >> i & 1 == 1).map(|i| all[i]);
                let o: Vec<StandardOpenOption> = chosen.collect();
                for way in 0..4 {
                    _ = std::fs::remove_file(&real);
                    if there {
                        std::fs::write(&real, "abc").unwrap();
                    }
                    let got = match way {
                        0 => files::rt_write_string(&path, "X", &o),
                        1 => files::rt_write(&path, &bytes([88]), &o),
                        2 => files::rt_write_lines(&path, [js("X")], &o),
                        _ => files::rt_new_buffered_writer(&path, &o).map(|w| {
                            w.write_text("X").unwrap();
                            w.close().unwrap();
                            Path::of("", &[]).unwrap()
                        }),
                    };
                    b += &folder.shown(got);
                    b += &std::fs::read_to_string(&real).unwrap_or("-".into());
                    b += if way < 3 { "|" } else { "\n" };
                }
            }
            b
        });
    }
    c.report();
}

fn reads(folder: &Folder, name: &str) -> String {
    let f = folder.file(name);
    let (s, p) = (f.get_path(), f.to_path());
    let scanned = |s: Result<Scanner, Throwable>| {
        folder.shown(s.and_then(|s| match s.has_next_line() {
            true => s.next_line(),
            false => Ok("none".into()),
        }))
    };
    let is = [
        files::exists(&p),
        files::not_exists(&p),
        files::is_directory(&p),
        files::is_regular_file(&p),
        f.exists(),
        f.is_directory(),
        f.is_file(),
    ];
    let is = is.map(|b| b.to_string()).concat();
    let length = if f.is_directory() { 0 } else { f.file_length() };
    let all = files::read_all_bytes(&p).map(|bytes| jvm::arrays::to_string(&bytes));
    [
        folder.shown(files::read_string(&p)),
        folder.shown(files::read_all_lines(&p)),
        folder.shown(all),
        match files::is_directory(&p) {
            true => "=".into(),
            false => folder.shown(files::size(&p)),
        },
        folder.shown(files::new_buffered_reader(&p).and_then(|r| r.read_line())),
        folder.shown(FileReader::open(&s).and_then(|r| r.read())),
        folder.shown(FileReader::open(&f).and_then(|r| r.read())),
        folder.shown(FileInputStream::open(&s).and_then(|r| r.read())),
        scanned(Scanner::from_file(&f)),
        scanned(Scanner::from_file(&p)),
        format!("{is}{length}"),
    ]
    .join("\n")
}

/// Each of them makes or changes the file, which is then as before.
fn writes(folder: &Folder, name: &str) -> String {
    let f = folder.file(name);
    let (s, p) = (f.get_path(), f.to_path());
    let w = |w: Result<Writer, Throwable>| {
        w.and_then(|w| {
            w.write_text("w")?;
            w.close()
        })
    };
    let o = |o: Result<jvm::OutputStream, Throwable>| {
        o.and_then(|o| {
            o.write(65)?;
            o.close()
        })
    };
    let pw = |w: Result<PrintWriter, Throwable>| {
        w.map(|w| {
            w.print("p");
            w.close();
        })
    };
    let made = |r: Result<Path, Throwable>| folder.shown(r);
    let done = |r: Result<(), Throwable>| folder.shown(r.map(|()| JString::default()));
    let mut b = String::new();
    for i in 0..16 {
        b += &match i {
            0 => made(files::rt_create_file(&p)),
            1 => made(files::rt_create_directory(&p)),
            2 => made(files::rt_create_directories(&p)),
            3 => folder.shown(f.rt_create_new_file()),
            4 => shown(Ok(f.rt_mkdir())),
            5 => shown(Ok(f.rt_mkdirs())),
            6 => made(files::rt_write_string(&p, "x", &[])),
            7 => made(files::rt_write(&p, &bytes([65]), &[])),
            8 => made(files::rt_write_lines(&p, ["a", "b"].map(js), &[])),
            9 => done(files::rt_new_buffered_writer(&p, &[]).and_then(|w| w.close())),
            10 => done(w(FileWriter::rt_open(&s))),
            11 => done(w(FileWriter::rt_open_with(&f, true))),
            12 => done(o(FileOutputStream::rt_open_with(&s, true))),
            13 => done(o(FileOutputStream::rt_open(&f))),
            14 => done(pw(PrintWriter::rt_open(&s))),
            _ => done(pw(PrintWriter::rt_open(&f))),
        };
        b += &tree(folder);
        b += "\n";
        folder.again();
    }
    b
}

/// Bytes that are not UTF-8.
const WRONG: &str = "80 C0 C2 C241 E0 E041 E080 E08041 E0A0 E0A041 E2 E282 E28241 ED EDA0 \
                     EDA080 EDA041 F0 F041 F080 F08080 F0808080 F09F F09F98 F09F9841 F490 \
                     F4908080 F5 F5808080 F8 FF";

fn hex(s: &str) -> Vec<u8> {
    let pairs = s.as_bytes().chunks(2);
    let byte = |b: &[u8]| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16);
    pairs.map(|b| byte(b).unwrap()).collect()
}

/// How many bytes are wrong, by the message.
fn length<T>(result: Result<T, Throwable>) -> String {
    match result {
        Ok(_) => "=".into(),
        Err(e) => e.to_jstring().to_string().pop().unwrap().into(),
    }
}

#[test]
fn files_are_made_and_read_as_by_the_jdk() {
    let folder = Folder::new("files");
    folder.again();
    let mut c = Cases::of(FILE_CASES);
    let names = [
        "ok",
        "none",
        "dir",
        "link",
        "broken",
        "dirlink",
        "ok/x",
        "none/x",
        "ok/x/y/z",
        "dirlink/x/y",
        "none/../new/x",
        "./none/./x",
        "none/x/..",
        "none/..",
        "dir//none/",
    ];
    for name in names {
        c.case(name, || {
            reads(&folder, name) + "\n" + &writes(&folder, name)
        });
    }
    // There is no `Path` of these.
    for name in ["a\0b", "a\u{10D83D}b/c"] {
        c.case(name, || {
            let f = folder.file(name);
            let got = [
                folder.shown(jvm::attempt(|| Ok(f.to_path()))),
                format!("{}{}{}", f.exists(), f.is_file(), f.is_directory()),
                format!("{}{}", f.file_length(), f.rt_mkdir()),
                folder.shown(f.rt_create_new_file()),
                folder.shown(FileReader::open(&f)),
                folder.shown(FileWriter::rt_open(&f)),
                f.rt_mkdirs().to_string(),
                tree(&folder),
            ];
            folder.again();
            got.concat()
        });
    }
    folder.with_loop.set(true);
    folder.again();
    for name in ["loop", "loop/x", "loop/x/y"] {
        c.case(name, || {
            reads(&folder, name) + "\n" + &writes(&folder, name)
        });
    }
    folder.with_loop.set(false);
    folder.again();
    c.case("wrong UTF-8", || {
        let (real, path) = (folder.join("wrong"), folder.path("wrong"));
        let mut b = String::new();
        for before in ["", "41", "41420A"] {
            for wrong in WRONG.split(' ') {
                for after in ["", "42", "42420A42", "EAB080"] {
                    let all = [before, wrong, after].concat();
                    std::fs::write(&real, hex(&all)).unwrap();
                    b += &length(files::read_string(&path));
                    b += &length(files::read_all_lines(&path));
                }
            }
            b += " ";
        }
        b
    });
    c.case("wrong UTF-8 where the room ends", || {
        let mut b = String::new();
        for wrong in WRONG.split(' ') {
            for after in ["", "42", "42424242"] {
                for room in 2..6 {
                    let from = std::io::Cursor::new(hex(&["414243", wrong, after].concat()));
                    let from = for_tests::input(from);
                    let strict = for_tests::strict_reader(from);
                    for _ in 0..3 {
                        let to = Array::new(room).unwrap();
                        b += &match strict.read_into(&to) {
                            Ok(-1) => "e".into(),
                            n => length(n),
                        };
                        let to = JString::from_char_array(&to).to_string();
                        b += &to.replace('\0', "");
                    }
                    b += " ";
                }
            }
        }
        b
    });
    c.case("wrong UTF-8 after a carriage return and a newline", || {
        let mut b = String::new();
        for wrong in WRONG.split(' ') {
            let from = std::io::Cursor::new(hex(&["410D0A", wrong].concat()));
            let strict = for_tests::strict_reader(for_tests::input(from));
            let r = BufferedReader::with_size(strict, 2).unwrap();
            b += &(res(r.read_line()) + &res(r.ready()) + &res(r.read_line()) + " ");
        }
        b
    });
    c.case("wrong UTF-8 in a Scanner", || {
        let (real, path) = (folder.join("scanned"), folder.path("scanned"));
        let mut b = String::new();
        for before in ["", "41420A", &"4120".repeat(700), &"EAB080".repeat(2731)] {
            for wrong in WRONG.split(' ') {
                for after in ["", "0A42"] {
                    std::fs::write(&real, hex(&[before, wrong, after].concat())).unwrap();
                    for s in [
                        Scanner::from_file(&path.to_file()),
                        Scanner::from_file(&path),
                    ] {
                        let (s, mut lines) = (s.unwrap(), JString::default());
                        while s.has_next_line() {
                            lines = lines.concat(s.next_line().unwrap()).concat("/");
                        }
                        b += &["=", &brief(&lines)].concat();
                    }
                }
            }
            b += " ";
        }
        b
    });
    c.case("text that is not UTF-16", || {
        let (real, path) = (folder.join("half"), folder.path("half"));
        let read = || folder.shown(files::read_string(&path));
        let mut b = String::new();
        for s in [
            half("a"),
            text(&[LOW]),
            half("a").concat("b\u{AC00}"),
            js("\u{1F600}"),
        ] {
            b += &folder.shown(files::rt_write_string(&path, &s, &[]));
            b += &if real.exists() { read() } else { "=-".into() };
            let lines = [js("ok"), s.clone(), js("end")];
            b += &folder.shown(files::rt_write_lines(&path, lines, &[]));
            b += &read();
            let through = |w: Writer| {
                let written = w.write_text("ok").and_then(|()| w.write_text(&s));
                folder.shown(
                    written
                        .and_then(|()| w.close())
                        .map(|()| JString::default()),
                )
            };
            b += &through(files::rt_new_buffered_writer(&path, &[]).unwrap().into());
            b += &read();
            b += &through(FileWriter::rt_open(path.to_file()).unwrap());
            b += &read();
            b += "\n";
            std::fs::remove_file(&real).unwrap();
        }
        b
    });
    c.case("lines of any kind", || {
        let path = folder.path("lines");
        let read =
            |p: Result<Path, Throwable>| folder.shown(p.and_then(|p| files::read_string(&p)));
        let some = [Some(js("a")), None, Some(js("b"))];
        let sorted = jvm::TreeSet::from(&jvm::List::of(["b", "a"].map(js)));
        let lines = (0..).map(|n| match n {
            2 => jvm::throw(Throwable::new("java.lang.IllegalStateException", "i")),
            _ => js("line"),
        });
        [
            read(files::rt_write_lines(&path, some, &[])),
            read(files::rt_write_lines(&path, ["x", "y"].map(js), &[])),
            read(files::rt_write_lines(&path, &sorted, &[])),
            folder.shown(files::rt_write_lines(&path, lines, &[])),
            read(Ok(path.clone())),
        ]
        .concat()
    });
    c.case("the exceptions of files", || {
        let mut b = JString::default();
        let mut add = |x: &dyn Fn(&JString) -> JString| b = x(&b);
        let all = [
            (Some("a"), Some("b"), Some("c")),
            (Some("a"), None, Some("c")),
            (Some("a"), Some("b"), None),
            (Some("a"), None, None),
            (None, Some("b"), Some("c")),
            (None, None, Some("c")),
            (None, None, None),
        ];
        let class = "java.nio.file.NoSuchFileException";
        for (file, other, reason) in all {
            let e = Throwable::for_files(class, file, other, reason);
            add(&|b| {
                b.concat(e.to_jstring())
                    .concat(jvm::string_of(&e.get_message()))
                    .concat(jvm::string_of(&e.get_file()))
                    .concat(jvm::string_of(&e.get_reason()))
                    .concat("\n")
            });
        }
        let e = Throwable::new("java.nio.file.FileSystemException", "a");
        let f = files::read_string(&folder.path("ok/x")).unwrap_err();
        let u = Throwable::from_cause("java.io.UncheckedIOException", f.clone());
        let same = u.get_cause().unwrap().same(&f);
        add(&|b| {
            b.concat(e.to_jstring())
                .concat(jvm::string_of(&e.get_file()))
                .concat(jvm::string_of(&e.get_reason()))
                .concat(jvm::string_of(&f.get_file()))
                .concat(jvm::string_of(&f.get_reason()))
                .concat(jvm::string_of(&same))
                .concat(u.to_jstring())
        });
        b.to_string().replace(folder.name(), "~")
    });
    c.report();
}

#[test]
fn files_that_may_not_be_touched_are_as_in_the_jdk() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new("denied");
    folder.again();
    let locked = folder.join("locked");
    std::fs::write(folder.join("secret"), "s").unwrap();
    std::fs::create_dir(&locked).unwrap();
    let allow = |name: &str, bits| {
        let bits = std::fs::Permissions::from_mode(bits);
        std::fs::set_permissions(folder.join(name), bits).unwrap();
    };
    allow("secret", 0);
    allow("locked", 0o555);
    if std::fs::read(folder.join("secret")).is_ok() {
        // The superuser may do everything.
        return;
    }
    let mut c = Cases::of(DENIED_CASES);
    for (name, _) in DENIED_CASES {
        c.case(name, || {
            let f = folder.file(name);
            let (s, p) = (f.get_path(), f.to_path());
            [
                reads(&folder, name),
                folder.shown(files::rt_create_file(&p)),
                folder.shown(files::rt_create_directory(&p)),
                folder.shown(files::rt_create_directories(&p)),
                folder.shown(f.rt_create_new_file()),
                shown(Ok(f.rt_mkdir())),
                shown(Ok(f.rt_mkdirs())),
                folder.shown(files::rt_write_string(&p, "x", &[])),
                folder.shown(files::rt_new_buffered_writer(&p, &[])),
                folder.shown(FileWriter::rt_open(&s)),
                folder.shown(PrintWriter::rt_open(&f)),
                folder.shown(FileOutputStream::rt_open_with(&s, true)),
            ]
            .join("\n")
        });
    }
    allow("locked", 0o755);
    c.report();
}

/// The JDK asks the system for the bits 0666 and 0777, as Rust does: the
/// umask takes from both the same.
#[test]
fn new_files_have_the_usual_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new("bits");
    let bits = |name: &str| {
        let what = std::fs::metadata(folder.join(name)).unwrap();
        what.permissions().mode() & 0o777
    };
    std::fs::write(folder.join("file"), "").unwrap();
    std::fs::create_dir(folder.join("folder")).unwrap();
    FileWriter::rt_open(folder.file("a")).unwrap();
    folder.file("b").rt_create_new_file().unwrap();
    files::rt_create_file(&folder.path("c")).unwrap();
    files::rt_write_string(&folder.path("d"), "", &[]).unwrap();
    assert!(folder.file("e/f").rt_mkdirs() && folder.file("g").rt_mkdir());
    files::rt_create_directory(&folder.path("h")).unwrap();
    files::rt_create_directories(&folder.path("i/j")).unwrap();
    assert_eq!(["a", "b", "c", "d"].map(bits), [bits("file"); 4]);
    assert_eq!(
        ["e", "e/f", "g", "h", "i", "i/j"].map(bits),
        [bits("folder"); 6]
    );
}

/// Every way to make a file (the first 12) or a folder.
type Way = (&'static str, fn(&str) -> Result<(), Throwable>);
const WAYS: [Way; 16] = [
    ("FileOutputStream", |x| {
        FileOutputStream::rt_open(x)?.close()
    }),
    ("FileOutputStream to append", |x| {
        FileOutputStream::rt_open_with(x, true)?.close()
    }),
    ("FileWriter", |x| FileWriter::rt_open(x)?.close()),
    ("PrintWriter", |x| {
        PrintWriter::rt_open(x).map(|w| w.close())
    }),
    ("createNewFile", |x| {
        File::new(x).rt_create_new_file().map(|new| assert!(new))
    }),
    ("createFile", |x| files::rt_create_file(&at(x)).map(|_| ())),
    ("write", |x| {
        files::rt_write(&at(x), &Array::new(1)?, &[]).map(|_| ())
    }),
    ("write with CREATE", |x| {
        files::rt_write(&at(x), &Array::new(1)?, &[Write, Create]).map(|_| ())
    }),
    ("write with CREATE_NEW", |x| {
        files::rt_write_string(&at(x), "x", &[CreateNew]).map(|_| ())
    }),
    ("writeString", |x| {
        files::rt_write_string(&at(x), "x", &[]).map(|_| ())
    }),
    ("write of lines", |x| {
        files::rt_write_lines(&at(x), ["x"].map(js), &[]).map(|_| ())
    }),
    ("newBufferedWriter", |x| {
        files::rt_new_buffered_writer(&at(x), &[])?.close()
    }),
    ("mkdir", |x| {
        assert!(File::new(x).rt_mkdir());
        Ok(())
    }),
    ("mkdirs", |x| {
        assert!(File::new(x).rt_mkdirs());
        Ok(())
    }),
    ("createDirectory", |x| {
        files::rt_create_directory(&at(x)).map(|_| ())
    }),
    ("createDirectories", |x| {
        files::rt_create_directories(&at(x)).map(|_| ())
    }),
];

fn at(name: &str) -> Path {
    Path::of(name, &[]).unwrap()
}

/// Nothing is made with more permission bits than `src/main.rs` has said
/// the original program gives, and nothing at all when it has said nothing.
#[test]
fn nothing_is_made_past_the_permission_bits_of_the_original() {
    let variable = "RUSTPORT_TEST_JVM_CAPS";
    if let Some(caps) = std::env::var_os(variable) {
        for caps in caps.to_str().unwrap().split_terminator(',') {
            if caps == "try" {
                let made = File::new("early").rt_create_new_file();
                assert!(made.unwrap_err().is_instance("java.lang.SecurityException"));
                continue;
            }
            let caps = caps.split(' ').map(|cap| u32::from_str_radix(cap, 8).ok());
            let caps: Vec<Option<u32>> = caps.collect();
            jvm::seal_mode_caps(caps[0], caps[1]);
        }
        println!("<<<");
        for (name, make) in WAYS {
            println!("{name}: {}", tried(|| make(name)));
        }
        // One that is there is only made anew by the options that make one.
        let writer = tried(|| FileWriter::rt_open("there")?.close());
        println!("{writer}{}", shown(files::read_string(&at("there"))));
        let there = files::rt_write_string(&at("there"), "new", &[Write]);
        println!(
            "{}{}>>>",
            shown(there),
            shown(files::read_string(&at("there")))
        );
        return;
    }
    const UNKNOWN: &str = "the permission bits the original program gives are not known";
    let more = |bits: &str, cap: &str| {
        format!("permission bits {bits} are more than the original program gives ({cap})")
    };
    // What is said before, and what files and folders are refused for.
    let cases = [
        ("", Some(UNKNOWN.to_string()), Some(UNKNOWN.to_string())),
        ("- -", None, None),
        ("666 777", None, None),
        ("7777 7777", None, None),
        (
            "644 755",
            Some(more("0666", "0644")),
            Some(more("0777", "0755")),
        ),
        ("666 0", None, Some(more("0777", "0000"))),
        ("0 777", Some(more("0666", "0000")), None),
        ("- 776", None, Some(more("0777", "0776"))),
        ("665 -", Some(more("0666", "0665")), None),
        // Only what is said first counts, and it has to be said first.
        (
            "644 0,- -",
            Some(more("0666", "0644")),
            Some(more("0777", "0000")),
        ),
        ("- -,0 0", None, None),
        (
            "try,- -",
            Some(UNKNOWN.to_string()),
            Some(UNKNOWN.to_string()),
        ),
    ];
    for (caps, file, folder) in cases {
        let here = Folder::new("caps");
        std::fs::write(here.join("there"), "old").unwrap();
        let got = run_again(&[(variable, caps)], b"", &here);
        let result = |name: &str, refused: &Option<String>| match refused {
            Some(why) => format!("!java.lang.SecurityException: {name}: {why}"),
            None => ".".to_string(),
        };
        let mut want = String::from("\n");
        let mut made = vec!["there"];
        for (i, (name, _)) in WAYS.iter().enumerate() {
            let refused = if i < 12 { &file } else { &folder };
            want += &format!("{name}: {}\n", result(name, refused));
            if refused.is_none() {
                made.push(name);
            }
        }
        // A file that is there is not emptied either.
        let text = if file.is_some() { "=old" } else { "=" };
        want += &format!("{}{text}\n=there=new||0", result("there", &file));
        assert_eq!(got, want, "{caps}");
        let there = std::fs::read_dir(&*here).unwrap();
        let mut there: Vec<_> = there
            .map(|x| x.unwrap().file_name().into_string().unwrap())
            .collect();
        there.sort();
        made.sort();
        assert_eq!(there, made, "{caps}");
    }
}

/// `disk.rs` looks at those bits, so nothing else may make a file or a
/// folder.
#[test]
fn only_one_module_makes_files() {
    const MAKING: [&str; 9] = [
        ".open(",
        "fs::create_dir",
        "DirBuilder",
        "File::create",
        "fs::write",
        "fs::copy",
        "fs::rename",
        "hard_link",
        "symlink",
    ];
    let folder = std::path::Path::new(file!()).parent().unwrap();
    let mut seen = Vec::new();
    for file in std::fs::read_dir(folder).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        if !name.ends_with(".rs") || name.starts_with("tests") {
            continue;
        }
        let code = std::fs::read_to_string(folder.join(&name)).unwrap();
        // The writers have an `open` of their own, which takes a closure.
        let code = code.replace(".open(|", "");
        if MAKING.iter().any(|making| code.contains(making)) {
            seen.push(name);
        }
    }
    assert_eq!(seen, ["disk.rs"]);
}

// -------------------------------------------------- programs of their own

/// The programs of `Program` in `JvmFiles.java`.
fn program(name: &str) -> Result<(), Throwable> {
    use jvm::system::{out, out_print, out_println};
    fn show(x: &str) {
        let here = std::env::current_dir().unwrap();
        out_println(&js(&x.replace(here.to_str().unwrap(), "~")));
    }
    fn tried<T: Value>(result: Result<T, Throwable>) {
        show(&shown(result));
    }
    let path = |name: &str| Path::of(name, &[]).unwrap();
    match name {
        "folders from here" => {
            FileWriter::rt_open("file")?.close()?;
            for s in [
                "n/x/y",
                "file",
                "file/x/y",
                "file/x/y/z",
                "",
                ".",
                "..",
                "/",
                "a/../b",
                "b",
                "./c/./d",
                "e/f/..",
                "g/..",
            ] {
                let made = files::rt_create_directories(&path(s));
                tried(made.map(|p| JString::from("[").concat(p.to_jstring()).concat("]")));
                tried(files::rt_create_directory(&path(s)));
            }
            for s in [
                "m/x/y", "file", "file/x/y", "", ".", "..", "/", "p/../q", "./r/./s", "t/u/..",
                "v/..",
            ] {
                let f = File::new(s);
                let made = format!("={} {} {}", f.rt_mkdir(), f.rt_mkdirs(), f.rt_mkdirs());
                show(&format!(
                    "{made}{}{}{}",
                    f.exists(),
                    f.is_directory(),
                    f.is_file()
                ));
            }
        }
        "this folder as a file" => {
            let here = path("");
            tried(files::read_string(&here));
            tried(files::rt_write_string(&here, "x", &[]));
            tried(files::rt_create_file(&here));
            show(&format!(
                "={} {}{}",
                files::exists(&here),
                files::is_directory(&here),
                files::is_regular_file(&here)
            ));
            tried(FileReader::open(""));
            tried(FileWriter::rt_open(""));
            tried(Scanner::from_file(&File::new("")));
            tried(Scanner::from_file(&here).map(|s| s.has_next_line()));
            tried(File::new("").rt_create_new_file());
            tried(File::new("a//b/").rt_create_new_file());
            tried(FileReader::open("a//b/"));
        }
        "the environment" => {
            for s in [
                "NAME", "EMPTY", "NONE", "KOREAN", "", "A=B", "NAME=x", "A\0B",
            ] {
                let value = jvm::string_of(&jvm::system::getenv(s));
                show(&format!("[{value}]"));
            }
        }
        "nothing is flushed" => {
            let small = PrintWriter::rt_open("small")?;
            let large = PrintWriter::new(FileWriter::rt_open("large")?);
            let direct = OutputStreamWriter::new(FileOutputStream::rt_open("direct")?);
            let direct = PrintWriter::new(direct);
            let wide = PrintWriter::new(FileWriter::rt_open("wide")?);
            let lines = files::rt_new_buffered_writer(&path("lines"), &[])?;
            for i in 0..3000 {
                let line = format!("line {i}");
                if i < 100 {
                    small.println(line.as_str());
                }
                if i < 9 {
                    wide.printf("%200d%-600s%0300d", &jvm::values!(i, "x", i))?;
                }
                large.println(line.as_str());
                direct.printf("%d,", &jvm::values!(i))?;
                lines.write_text(line)?;
                lines.new_line()?;
            }
            PrintWriter::new(out()).println("lost");
            out_println("said");
        }
        "two ways to the screen" => {
            let w = PrintWriter::new(out());
            let at_once = PrintWriter::with_flush(out(), true);
            let b = BufferedWriter::new(OutputStreamWriter::new(out()));
            w.print("1");
            out_print("2");
            at_once.print("3");
            at_once.println("4");
            b.write_text("5")?;
            out_print("6");
            w.flush();
            out().write_part(&bytes([65, 66, 67]), 1, 2)?;
            b.flush()?;
            out().write_bytes(&bytes([10]))?;
            b.write_text("7")?;
            b.close()?;
            out_println("8");
            w.println("9");
            w.close();
        }
        "a report" => {
            let w = PrintWriter::new(FileWriter::rt_open("notes.txt")?);
            w.println("tea 2");
            w.println("\u{CEE4}\u{D53C} 3");
            w.close();
            let w = FileWriter::rt_open_with("notes.txt", true)?;
            w.write_text("tea 4\n")?;
            w.close()?;
            let sums = jvm::TreeMap::<JString, i32>::new();
            let r = BufferedReader::new(FileReader::open("notes.txt")?);
            while let Some(line) = r.read_line()? {
                let parts = line.split(" ");
                let n = jvm::integer::parse_int(parts.get(1)?)?;
                sums.merge(parts.get(0)?, n, |a, b| Ok(Some(a + b)))?;
            }
            r.close()?;
            let report = Path::of("out", &["report.txt".into()])?;
            files::rt_create_directories(&report.get_parent().unwrap())?;
            let lines = jvm::ArrayList::new();
            for e in sums.entry_set() {
                lines.add(jvm::concat!(e.get_key(), "=", e.get_value()));
            }
            files::rt_write_lines(&report, &lines, &[])?;
            files::rt_write_string(&report, "end\n", &[Append])?;
            out_print(&files::read_string(&report)?);
            let (all, size) = (files::read_all_lines(&report)?, files::size(&report)?);
            out_println(&jvm::concat!(all, " ", size));
            let s = Scanner::from_file(&File::new("notes.txt"))?;
            while s.has_next() {
                out_print(&jvm::concat!(s.next()?, s.next_int()?, ";"));
            }
            s.close();
            let f = File::new("notes.txt");
            out_println(&jvm::concat!(f.get_name(), f.exists(), f.file_length()));
        }
        "no such file" => _ = Scanner::from_file(&File::new("missing.txt"))?,
        "no such path" => _ = files::read_all_lines(&path("missing.txt"))?,
        _ => unreachable!("{name}"),
    }
    Ok(())
}

/// The current folder and the environment: the test runs itself again for
/// each program, in a folder of its own.
#[test]
fn programs_with_files_match_the_jdk() {
    let variable = "RUSTPORT_TEST_JVM_FILES";
    if let Some(name) = std::env::var_os(variable) {
        jvm::seal_mode_caps(Some(0o666), Some(0o777));
        print!("<<<");
        std::io::stdout().flush().unwrap();
        jvm::run_main(|| program(name.to_str().unwrap()));
        println!(">>>");
        return;
    }
    let mut fails = Fails::default();
    for (name, want) in PROGRAM_CASES {
        let folder = Folder::new(&name.replace(' ', "-"));
        let variables = [
            (variable, *name),
            ("NAME", "a name"),
            ("EMPTY", ""),
            ("KOREAN", "\u{AC00}"),
        ];
        let got = run_again(&variables, b"", &folder) + &tree(&folder);
        fails.check(name, &got, want);
    }
    fails.report();
}
