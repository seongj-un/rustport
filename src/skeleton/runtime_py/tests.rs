//! The Python runtime against CPython: every expected value comes from
//! `expected.rs`, which `cpython_expected.py` wrote with the server's
//! python3 (run it again after changing an input there).

use indexmap::IndexMap;

use super::runtime_py_tests as py;
use py::argparse::{
    Action, Arg, ArgValue, ArgumentParser, Nargs, SubParser, Subparsers, TypeError,
};
use py::{Num, PyRepr, Value};

include!("expected.rs");

/// `Err((class, message))` as the tables write it.
fn err_of(e: py::PyErr) -> (String, String) {
    (e.class, e.message)
}

#[test]
fn floats_print_like_repr() {
    for (x, want) in FLOAT_REPR {
        assert_eq!(py::float_repr(*x), *want, "{x:?}");
        assert_eq!(py::str(x), *want);
    }
    assert_eq!(py::float_repr(f64::NAN), "nan");
    assert_eq!(py::float_repr(f64::NEG_INFINITY), "-inf");
}

#[test]
fn format_specs_match_cpython() {
    for (x, spec, want) in FLOAT_FORMAT {
        assert_eq!(
            py::format(x, spec).unwrap(),
            *want,
            "format({x:?}, {spec:?})"
        );
    }
    for (n, spec, want) in INT_FORMAT {
        assert_eq!(py::format(n, spec).unwrap(), *want, "format({n}, {spec:?})");
    }
    for (s, spec, want) in STR_FORMAT {
        assert_eq!(
            py::format(*s, spec).unwrap(),
            *want,
            "format({s:?}, {spec:?})"
        );
    }
    for (kind, spec, want) in FORMAT_ERRORS {
        let got = match *kind {
            "float" => py::format(&1.5_f64, spec),
            "int" => py::format(&3_i64, spec),
            _ => py::format("x", spec),
        };
        assert_eq!(got.unwrap_err().message, *want, "{kind} {spec:?}");
    }
    // `Num` keeps int and float apart.
    assert_eq!(py::format(&Num::Int(3), "").unwrap(), "3");
    assert_eq!(py::format(&Num::Float(3.0), "").unwrap(), "3.0");
}

#[test]
fn percent_formatting_matches_cpython() {
    use py::Arg as A;
    let args: Vec<Vec<A>> = vec![
        vec![A::Int(3)],
        vec![A::Float(1.23456)],
        vec![A::from("ab")],
        vec![A::from("a"), A::from("b")],
        vec![A::Int(7)],
        vec![A::Int(255), A::Int(8)],
        vec![],
        vec![A::Int(5)],
        vec![A::Float(12345.678)],
        vec![A::Float(1.0)],
        vec![A::from("abcdef")],
        vec![A::Int(-7)],
        vec![A::Int(7)],
        vec![A::from("a")],
        vec![A::Float(f64::INFINITY)],
    ];
    assert_eq!(args.len(), PERCENT.len());
    for ((template, want), args) in PERCENT.iter().zip(args) {
        assert_eq!(py::percent(template, &args).unwrap(), *want, "{template}");
    }
}

/// `IOError` and `EnvironmentError` are other names of `OSError`.
#[test]
fn exception_aliases_are_the_same_class() {
    for alias in ["IOError", "EnvironmentError"] {
        assert!(py::is_subclass("FileNotFoundError", alias));
        assert!(py::is_subclass("OSError", alias));
        assert!(py::is_subclass(alias, "OSError"));
        assert!(!py::is_subclass("ValueError", alias));
    }
}

/// Python's int has no limit; past i64 the program stops (v1 range)
/// instead of saturating or wrapping.
#[test]
fn int_overflow_stops_instead_of_saturating_or_wrapping() {
    let stops = |f: fn()| std::panic::catch_unwind(f).is_err();
    assert_eq!(py::round_to_int(9.2e18).unwrap(), 9_200_000_000_000_000_000);
    assert_eq!(py::round_to_int(i64::MIN as f64).unwrap(), i64::MIN);
    assert!(stops(|| {
        let _ = py::round_to_int(1e19);
    }));
    assert!(stops(|| {
        let _ = py::round_to_int(-(i64::MIN as f64));
    }));
    assert!(stops(|| {
        let _ = py::round_to_int(-1e19);
    }));
    assert!(stops(|| {
        let mut c: py::Counter<String, i64> = py::Counter::new();
        c.add("a".into(), i64::MAX);
        c.add("a".into(), 1);
    }));
    assert!(stops(|| {
        let mut c: py::Counter<String, i64> = py::Counter::new();
        c.add("a".into(), i64::MAX);
        c.add("b".into(), 1);
        let _ = c.total();
    }));
}

/// The sums CPython 3.12.13 and 3.13.15 print differently from 3.14
/// (`SUMS`): an int added to a float sum loses what the addition rounds
/// away, and only floats keep it.
const SUMS_BEFORE_3_14: &[(&[Num], &str)] = &[
    (
        &[
            Num::Float(54.96),
            Num::Float(86.1),
            Num::Int(77),
            Num::Float(52.32),
            Num::Float(67.14),
            Num::Int(388),
            Num::Float(4.28),
            Num::Float(82.36),
            Num::Int(304),
        ],
        "1116.1599999999999",
    ),
    (
        &[
            Num::Float(98.81),
            Num::Int(63),
            Num::Int(437),
            Num::Float(48.35),
            Num::Float(6.66),
        ],
        "653.8199999999999",
    ),
    (
        &[Num::Float(0.5), Num::Int(1 << 53), Num::Int(1), Num::Int(1)],
        "9007199254740992.0",
    ),
    (&[Num::Float(0.1), Num::Float(0.2), Num::Float(0.3)], "0.6"),
];

/// One test: the version is the program's, so two tests at once would
/// change it for each other.
#[test]
fn sums_match_cpython() {
    let show = |start: Num, items: &[Num]| py::str(&py::sum(items.iter().copied(), start));
    for (start, items, want) in SUMS {
        assert_eq!(show(*start, items), *want, "sum({items:?}, {start:?})");
    }
    // As the prompt writes the calls, with the items the signatures have.
    assert_eq!(py::sum(vec![0.1, 0.2, 0.3], 0).as_f64(), 0.6);
    assert_eq!(py::str(&py::sum([0.1, 0.2, 0.3], 0.5)), "1.1");
    assert_eq!(py::str(&py::sum(Vec::<f64>::new(), 0)), "0");
    assert_eq!(py::str(&py::sum([1_i64, 2], 0)), "3");

    py::set_python_minor(13);
    let before: Vec<String> = SUMS_BEFORE_3_14
        .iter()
        .map(|(items, _)| show(Num::Int(0), items))
        .collect();
    py::set_python_minor(14);
    let want: Vec<&str> = SUMS_BEFORE_3_14.iter().map(|(_, want)| *want).collect();
    assert_eq!(before, want);
}

#[test]
#[should_panic(expected = "outside rustport v1")]
fn a_sum_of_ints_beyond_64_bits_stops() {
    py::sum([i64::MAX, 1], 0);
}

#[test]
fn rounding_and_division_match_cpython() {
    for (x, n, want) in ROUND {
        let got = py::round(*x, *n);
        assert!(
            got == *want && got.is_sign_negative() == want.is_sign_negative(),
            "round({x}, {n}) = {got}, want {want}"
        );
    }
    for (x, want) in ROUND_TO_INT {
        assert_eq!(py::round_to_int(*x).unwrap(), *want, "round({x})");
    }
    for (n, d, want) in ROUND_INT {
        assert_eq!(py::round_int(*n, *d), *want, "round({n}, {d})");
    }
    for (a, b, q, r) in FLOOR_DIV {
        assert_eq!(py::floor_div(*a, *b).unwrap(), *q, "{a} // {b}");
        assert_eq!(py::modulo(*a, *b).unwrap(), *r, "{a} % {b}");
    }
    for (a, b, q, r) in FLOOR_DIV_F64 {
        let (gq, gr) = (
            py::floor_div_f64(*a, *b).unwrap(),
            py::modulo_f64(*a, *b).unwrap(),
        );
        assert!(
            gq == *q && gq.is_sign_negative() == q.is_sign_negative(),
            "{a} // {b} = {gq}"
        );
        assert!(
            gr == *r && gr.is_sign_negative() == r.is_sign_negative(),
            "{a} % {b} = {gr}"
        );
    }
    for e in [
        py::floor_div(1, 0).unwrap_err(),
        py::modulo(1, 0).unwrap_err(),
        py::true_div(1.0, 0.0).unwrap_err(),
        py::modulo_f64(1.0, 0.0).unwrap_err(),
    ] {
        assert_eq!(e.class, "ZeroDivisionError");
        assert_eq!(e.message, ZERO_DIVISION);
    }
}

#[test]
fn numbers_parse_like_int_and_float() {
    for (text, want) in INT_PARSE {
        let got = py::int_parse(text).map(|n| n.to_string()).map_err(err_of);
        let want = want
            .map(str::to_string)
            .map_err(|(c, m)| (c.to_string(), m.to_string()));
        // Python reads the digits of other scripts too (`'٣'` is 3); the
        // runtime reads ASCII digits only.
        if *text == "٣" {
            assert!(got.is_err());
            continue;
        }
        assert_eq!(got, want, "int({text:?})");
    }
    for (text, want) in FLOAT_PARSE {
        let got = py::float_parse(text).map(py::float_repr).map_err(err_of);
        let want = want
            .map(str::to_string)
            .map_err(|(c, m)| (c.to_string(), m.to_string()));
        assert_eq!(got, want, "float({text:?})");
    }
}

#[test]
fn strings_match_cpython() {
    for (s, want) in REPR_STR {
        assert_eq!(py::repr_str(s), *want, "repr({s:?})");
    }
    for (s, width, fill, center, ljust, rjust) in CENTER {
        assert_eq!(
            py::center(s, *width, *fill),
            *center,
            "{s:?}.center({width})"
        );
        assert_eq!(py::ljust(s, *width, *fill), *ljust);
        assert_eq!(py::rjust(s, *width, *fill), *rjust);
    }
    for (s, sep, n, want) in SPLIT {
        assert_eq!(
            py::split(s, *sep, *n).unwrap(),
            *want,
            "{s:?}.split({sep:?}, {n})"
        );
    }
    assert_eq!(
        py::split("a", Some(""), -1).unwrap_err().message,
        "empty separator"
    );
    for (s, want) in STRIP {
        assert_eq!(py::strip(s, None), *want, "{s:?}.strip()");
    }
    for (s, want) in SPLITLINES {
        assert_eq!(py::splitlines(s, false), *want, "{s:?}.splitlines()");
    }
    for (s, a, b, want) in SLICE {
        assert_eq!(py::slice(s, *a, *b), *want, "{s:?}[{a:?}:{b:?}]");
    }
    assert_eq!(py::len("한글abc"), 5);
    assert_eq!(
        py::char_at("abc", 5).unwrap_err().message,
        "string index out of range"
    );
}

#[test]
fn containers_print_like_str() {
    let list: Vec<Value> = vec![
        Value::Int(1),
        Value::Float(2.0),
        Value::from("a"),
        Value::None,
        Value::Bool(true),
    ];
    assert_eq!(py::str(&list), STR_LIST);
    assert_eq!(py::str(&("a".to_string(), 1.5_f64)), STR_TUPLE);
    assert_eq!(py::str(&(1_i64,)), STR_SINGLE_TUPLE);
    let mut dict: IndexMap<String, Value> = IndexMap::new();
    dict.insert("k".into(), Value::List(vec![Value::Int(1)]));
    dict.insert("j".into(), Value::None);
    assert_eq!(py::str(&dict), STR_DICT);
}

#[test]
fn sorting_is_stable_also_in_reverse() {
    let items: Vec<(String, i64)> = SORT_ITEMS
        .iter()
        .map(|(a, b)| (a.to_string(), *b))
        .collect();
    let by_count = py::sorted_by_key(&items, |p| p.1, true);
    let names: Vec<&str> = by_count.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(names, SORT_BY_COUNT_REVERSE);
    let by_neg = py::sorted_by_key(&items, |p| (-p.1, p.0.clone()), false);
    let names: Vec<&str> = by_neg.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(names, SORT_BY_NEG_THEN_NAME);
    let mut counts: py::Counter<String, f64> = py::Counter::new();
    for (k, v) in [("x", 1.5), ("y", 2.0), ("z", 2.0), ("x", 0.5)] {
        counts.add(k.to_string(), v);
    }
    let common: Vec<(String, f64)> = counts.most_common(None);
    let want: Vec<(String, f64)> = MOST_COMMON
        .iter()
        .map(|(k, v)| (k.to_string(), *v))
        .collect();
    assert_eq!(common, want);
    assert_eq!(counts.get(&"nobody".to_string()), 0.0_f64);
}

fn sample_value() -> Value {
    let mut nested = IndexMap::new();
    nested.insert("b".to_string(), Value::Int(1));
    nested.insert("a".to_string(), Value::List(vec![Value::None]));
    let mut map = IndexMap::new();
    map.insert("name".to_string(), Value::from("Zoë \"q\" \\ \n\t"));
    map.insert("n".to_string(), Value::Int(3));
    map.insert("x".to_string(), Value::Float(1.0));
    map.insert("big".to_string(), Value::Float(1e16));
    map.insert("small".to_string(), Value::Float(1e-5));
    map.insert("none".to_string(), Value::None);
    map.insert("ok".to_string(), Value::Bool(true));
    map.insert(
        "list".to_string(),
        Value::List(vec![
            Value::Int(1),
            Value::Float(2.5),
            Value::List(vec![]),
            Value::Dict(IndexMap::new()),
        ]),
    );
    map.insert("nested".to_string(), Value::Dict(nested));
    map.insert("emoji".to_string(), Value::from("😀"));
    map.insert("nan".to_string(), Value::Float(f64::NAN));
    Value::Dict(map)
}

#[test]
fn json_dumps_matches_cpython() {
    let v = sample_value();
    assert_eq!(
        py::json::dumps(&v, &py::json::Options::default()),
        JSON_DEFAULT
    );
    let indent = py::json::Options {
        ensure_ascii: false,
        ..py::json::Options::indent(2)
    };
    assert_eq!(py::json::dumps(&v, &indent), JSON_INDENT_NO_ASCII);
    let compact = py::json::Options {
        sort_keys: true,
        separators: Some((",".into(), ":".into())),
        ..py::json::Options::default()
    };
    assert_eq!(py::json::dumps(&v, &compact), JSON_SORTED_COMPACT);
    // Serializable structs print their fields in order.
    #[derive(serde::Serialize)]
    struct Row {
        key: String,
        total: f64,
        count: i64,
        top: Option<String>,
    }
    let row = Row {
        key: "a".into(),
        total: 2.0,
        count: 3,
        top: None,
    };
    assert_eq!(
        py::json::dumps_value(&row, &py::json::Options::default()),
        "{\"key\": \"a\", \"total\": 2.0, \"count\": 3, \"top\": null}"
    );
}

#[test]
fn json_loads_matches_cpython() {
    for (text, want) in JSON_LOADS {
        let got = py::json::loads(text)
            .map(|v| {
                py::json::dumps(
                    &v,
                    &py::json::Options {
                        ensure_ascii: false,
                        ..py::json::Options::default()
                    },
                )
            })
            .map_err(err_of);
        let want = want
            .map(str::to_string)
            .map_err(|(c, m)| (c.to_string(), m.to_string()));
        assert_eq!(got, want, "json.loads({text:?})");
    }
}

fn csv_rows(text: &str, raw_newlines: bool) -> Result<String, py::PyErr> {
    let input = py::TextIO::from_text(text, if raw_newlines { Some("") } else { None });
    let mut reader = py::csv::Reader::new(input);
    let mut out = Vec::new();
    while let Some(row) = reader.next_row()? {
        out.push(format!(
            "{}:{}#{}",
            reader.line_num,
            row.join("|"),
            row.len()
        ));
    }
    Ok(out.join("; "))
}

#[test]
fn csv_reading_matches_cpython() {
    for (text, raw, want) in CSV_READ {
        let got = csv_rows(text, *raw).map_err(err_of);
        let want = want
            .map(str::to_string)
            .map_err(|(c, m)| (c.to_string(), m.to_string()));
        assert_eq!(got, want, "csv.reader({text:?})");
    }
    for (text, want) in CSV_DICT {
        let mut reader = py::csv::DictReader::new(py::TextIO::from_text(text, Some("")));
        let fields = reader.fieldnames().unwrap();
        let mut out = vec![format!("fields={}", fields.py_repr())];
        while let Some(row) = reader.next_row().unwrap() {
            let items: Vec<(String, Option<String>)> = row.values.clone().into_iter().collect();
            out.push(format!(
                "{}:{}|rest={}",
                reader.line_num(),
                items.py_repr(),
                row.rest.py_repr()
            ));
        }
        assert_eq!(out.join("; "), *want, "DictReader({text:?})");
    }
}

/// Each text as its length and its last nine characters.
fn shown(texts: &[String]) -> String {
    let texts = texts.iter().map(|t| {
        let tail = py::slice(t, Some(-9), None);
        format!("{}:{}", py::len(t), py::repr(&tail))
    });
    texts.collect::<Vec<_>>().join("; ")
}

/// `open(path, newline=...)`: `None` makes every line break a `\n`, `""`
/// ends a line at each and changes none, any other ends it only there.
#[test]
fn the_lines_of_a_file_end_as_newline_says() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.txt");
    let path = path.to_str().unwrap();
    for (text, newline, want) in FILE_LINES {
        std::fs::write(path, text).unwrap();
        let file = py::TextIO::open(path, None, *newline).unwrap();
        let lines = file.lines().unwrap();
        assert_eq!(shown(&lines), *want, "{text:?} with {newline:?}");
    }
}

/// `input(prompt)`: what it gives, or the message of its `EOFError`. The
/// prompt is all it writes, also where nothing is left to read.
fn input(prompt: &str) -> String {
    let mut line = Ok(String::new());
    let written = py::captured(|| line = py::input(prompt));
    assert_eq!(written, prompt);
    line.unwrap_or_else(|e| {
        assert_eq!(e.class, "EOFError");
        e.message
    })
}

/// Runs the running test again with `key` set to `value` and `stdin` as its
/// standard input, of which a process has one. The error is its output.
fn again(key: &str, value: &str, stdin: String) -> Result<(), String> {
    let name = std::thread::current().name().unwrap().to_string();
    let run = crate::exec::run(&crate::exec::Spec {
        argv: vec![
            std::env::current_exe().unwrap().into(),
            "--exact".into(),
            name.into(),
        ],
        cwd: std::env::temp_dir(),
        env: crate::exec::Env::Clean(vec![(key.into(), value.into())]),
        stdin: crate::exec::Stdin::Bytes(stdin.into_bytes()),
        timeout: std::time::Duration::from_secs(60),
        output_cap: 64 * 1024,
        limits: None,
        confine: None,
    })
    .unwrap();
    let out = String::from_utf8_lossy(&run.stdout);
    if run.status.success() && out.contains("1 passed") {
        return Ok(());
    }
    Err(out.into_owned())
}

/// Issue #250: `input()` and `readline()` take no more than their line. At a
/// terminal the next one is typed after the answer to this one, so a runtime
/// that reads to the end would wait for the end first.
#[test]
fn a_line_is_read_no_further_than_its_end() {
    let key = "RUSTPORT_TEST_LINE";
    if std::env::var_os(key).is_none() {
        again(key, "1", "a\nb\nc\nd".into()).unwrap_or_else(|out| panic!("{out}"));
        return;
    }
    assert_eq!(input("이름? "), "a");
    assert_eq!(py::sys::stdin().readline().unwrap(), "b\n");
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut rest).unwrap();
    assert_eq!(rest, "c\nd");
    assert_eq!(input(""), "EOF when reading a line");
}

/// Issue #247: CPython changes no line break of `sys.stdin` on Linux and
/// macOS and ends a line at `\n` only, and all that read it share one
/// stream. The test runs itself again for each text, as a process has one
/// standard input.
#[test]
fn stdin_reads_like_cpython() {
    let key = "RUSTPORT_TEST_STDIN";
    if let Some(row) = std::env::var_os(key) {
        let row: usize = row.to_str().unwrap().parse().unwrap();
        let (how, n, rest, want) = STDIN[row];
        let mut out = Vec::new();
        for step in how.split('+') {
            // `sys.stdin` by its name each time, as the original writes it.
            let stdin = py::sys::stdin();
            match step {
                "for" | "readlines" => out.extend(stdin.lines().unwrap()),
                "readline" => out.push(stdin.readline().unwrap()),
                "read" => out.push(stdin.read().unwrap()),
                "splitlines" => out.extend(py::splitlines(&stdin.read().unwrap(), false)),
                "csv" => {
                    for row in py::csv::Reader::new(stdin) {
                        match row {
                            Ok(row) => out.push(row.join("|")),
                            Err(e) => {
                                out.push(e.message);
                                break;
                            }
                        }
                    }
                }
                _ => out.push(input("> ")),
            }
        }
        assert_eq!(shown(&out), want, "{how}: {n} `a` and {rest:?}");
        return;
    }
    let mut failed = Vec::new();
    for (row, (_, n, rest, _)) in STDIN.iter().enumerate() {
        let text = "a".repeat(*n) + rest;
        if let Err(out) = again(key, &row.to_string(), text) {
            failed.push(out);
        }
    }
    let count = failed.len();
    assert!(
        failed.is_empty(),
        "{count} of {}: {}",
        STDIN.len(),
        failed.concat()
    );
}

/// Issue #280: standard input lives as long as the program, so what was read
/// to its end does not stay in memory (4 bytes for each character). Linux
/// says how much a process holds.
#[cfg(target_os = "linux")]
#[test]
fn standard_input_read_to_its_end_is_freed() {
    const SIZE: usize = 36 << 20;
    let key = "RUSTPORT_TEST_STDIN_FREED";
    let Some(how) = std::env::var_os(key) else {
        for how in ["read", "lines"] {
            let text = "a".repeat(SIZE - 1) + "\n";
            again(key, how, text).unwrap_or_else(|out| panic!("{how}: {out}"));
        }
        return;
    };
    let held = || -> usize {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find(|l| l.starts_with("VmRSS:")).unwrap();
        line.split_whitespace().nth(1).unwrap().parse().unwrap()
    };
    let before = held();
    let stdin = py::sys::stdin();
    if how == "read" {
        assert_eq!(stdin.read().unwrap().len(), SIZE);
    } else {
        // The last `readline` frees the text as `read` does.
        let text = py::TextIO::from_text(&stdin.read().unwrap(), None);
        assert_eq!(text.lines().unwrap()[0].len(), SIZE);
        assert_eq!(text.readline().unwrap(), "");
        assert_eq!(text.read().unwrap(), "");
        assert!(held() < before + (SIZE >> 9), "{} KiB", held());
    }
    assert_eq!(stdin.read().unwrap(), "");
    assert!(
        held() < before + (SIZE >> 9),
        "{before} KiB, then {}",
        held()
    );
}

#[test]
fn csv_writing_matches_cpython() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.csv");
    let path = path.to_str().unwrap();
    let out = py::TextIO::rt_open_write(path, "w", None, Some("")).unwrap();
    let mut writer = py::csv::Writer::new(out);
    for row in [
        vec!["a", "b,c", "q\"q", "line\nbreak", ""],
        vec![""],
        vec!["x", "", "1.5"],
    ] {
        let row: Vec<String> = row.into_iter().map(String::from).collect();
        writer.writerow(&row).unwrap();
    }
    drop(writer);
    assert_eq!(std::fs::read_to_string(path).unwrap(), CSV_WRITE);
}

/// `csv.writer(sys.stdout)` writes where `print` writes, in order.
#[test]
fn csv_writes_to_stdout_between_prints() {
    let out = py::captured(|| {
        py::print("start");
        let mut w = py::csv::Writer::new(py::sys::stdout());
        w.writerow(&["x".to_string(), "y,z".to_string()]).unwrap();
        py::print("middle");
        let mut dw =
            py::csv::DictWriter::new(py::sys::stdout(), &["k".to_string(), "v".to_string()]);
        dw.writeheader().unwrap();
        let mut row = indexmap::IndexMap::new();
        row.insert("k".to_string(), "1".to_string());
        row.insert("v".to_string(), "q\"q".to_string());
        dw.writerow(&row).unwrap();
        py::print("end");
    });
    assert_eq!(out, CSV_TO_STDOUT);
    // A stream for reading only is still not writable.
    assert!(py::sys::stdin().write("x").is_err());
}

fn positive_int(text: &str) -> Result<ArgValue, TypeError> {
    let value = py::int_parse(text).unwrap_or(0);
    if value < 1 {
        return Err(TypeError::Message(format!(
            "expected a positive integer, got {}",
            py::repr_str(text)
        )));
    }
    Ok(ArgValue::Int(value))
}

fn csvsum_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new(Some("csvsum"))
        .description("Group CSV rows by a column and summarize a numeric column.");
    p.add_argument(Arg::positional("file").help("input CSV file, or '-' to read standard input"));
    p.add_argument(
        Arg::option(&["-g", "--group-by"])
            .default("region")
            .metavar("COLUMN")
            .help("column to group rows by (default: %(default)s)"),
    );
    p.add_argument(
        Arg::option(&["-v", "--value"])
            .default("amount")
            .metavar("COLUMN")
            .help("numeric column to summarize (default: %(default)s)"),
    );
    p.add_argument(
        Arg::option(&["-i", "--item"])
            .metavar("COLUMN")
            .help("also show the top value of this column in each group"),
    );
    p.add_argument(
        Arg::option(&["-s", "--sort"])
            .choices(&["avg", "count", "name", "total"])
            .default("total")
            .help("group order (default: %(default)s)"),
    );
    p.add_argument(
        Arg::option(&["--top"])
            .type_fn("positive_int", positive_int)
            .metavar("N")
            .help("show only the first N groups"),
    );
    p.add_argument(
        Arg::option(&["-f", "--format"])
            .choices(&["text", "json"])
            .default("text"),
    );
    p.add_argument(
        Arg::option(&["-o", "--output"])
            .type_path()
            .metavar("FILE")
            .help("write the report to FILE instead of standard output"),
    );
    p
}

fn tool_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new(Some("tool")).epilog(
        "See the manual for the well-known options and long-winded explanations of everything.",
    );
    p.add_argument(
        Arg::positional("inputs")
            .nargs(Nargs::OneOrMore)
            .help("files"),
    );
    p.add_argument(
        Arg::positional("out")
            .nargs(Nargs::Optional)
            .default("-")
            .help("where to write"),
    );
    p.add_argument(
        Arg::option(&["-n", "--count"])
            .type_int()
            .default(3_i64)
            .choice_values(vec![ArgValue::Int(1), ArgValue::Int(2), ArgValue::Int(3)])
            .help("how many"),
    );
    p.add_argument(
        Arg::option(&["-q", "--quiet"])
            .action(Action::StoreTrue)
            .help("say less"),
    );
    p.add_argument(
        Arg::option(&["-v", "--verbose"])
            .action(Action::Count)
            .help("say more"),
    );
    p.add_argument(
        Arg::option(&["--tag"])
            .action(Action::Append)
            .help("a tag; may repeat"),
    );
    p.add_argument(Arg::option(&["--ratio"]).type_float().help("a number"));
    p.add_argument(
        Arg::option(&["--pair"])
            .nargs(Nargs::Exactly(2))
            .metavar("X"),
    );
    p.add_argument(Arg::option(&["--very-long-option-name-that-is-long"]).help(
        "this option has a name longer than the help position so its help goes on the next line",
    ));
    p
}

fn value_repr(v: &ArgValue) -> String {
    match v {
        ArgValue::None => "None".into(),
        ArgValue::Bool(b) => if *b { "True" } else { "False" }.into(),
        ArgValue::Int(i) => i.to_string(),
        ArgValue::Float(x) => py::float_repr(*x),
        ArgValue::Str(s) => py::repr_str(s),
        ArgValue::Path(p) => p.py_repr(),
        ArgValue::List(items) => format!(
            "[{}]",
            items.iter().map(value_repr).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// What the Python probe printed: `ok k=v ...` or `exit 2: <stderr>`.
fn outcome(p: &ArgumentParser, argv: &[&str]) -> String {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    match p.try_parse_args(&argv) {
        Ok(ns) => format!(
            "ok {}",
            ns.values
                .iter()
                .map(|(k, v)| format!("{k}={}", value_repr(v)))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Err(message) => format!("exit 2: {}{}: error: {message}\n", p.format_usage(), p.prog),
    }
}

#[test]
fn argparse_usage_and_help_match_cpython() {
    assert_eq!(csvsum_parser().format_usage(), CSVSUM_USAGE);
    assert_eq!(csvsum_parser().format_help(), CSVSUM_HELP);
    assert_eq!(tool_parser().format_usage(), TOOL_USAGE);
    assert_eq!(tool_parser().format_help(), TOOL_HELP);
}

#[test]
fn argparse_parsing_and_errors_match_cpython() {
    for (argv, want) in CSVSUM_PARSE {
        assert_eq!(outcome(&csvsum_parser(), argv), *want, "csvsum {argv:?}");
    }
    for (argv, want) in TOOL_PARSE {
        assert_eq!(outcome(&tool_parser(), argv), *want, "tool {argv:?}");
    }
}

// ---- commands (`add_subparsers`)

fn notes_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new(Some("notes")).description("Keep notes in a file.");
    p.add_argument(
        Arg::option(&["--file"])
            .default("notes.txt")
            .help("the notes file (default: %(default)s)"),
    );
    p.add_argument(
        Arg::option(&["-v", "--verbose"])
            .action(Action::StoreTrue)
            .help("say more"),
    );
    p.add_subparsers(
        Subparsers::new()
            .dest("command")
            .required(true)
            .help("what to do"),
    );
    let add = p.add_parser(
        "add",
        SubParser::new()
            .help("add a note")
            .description("Add one note."),
    );
    add.add_argument(Arg::positional("text").help("the note"));
    add.add_argument(
        Arg::option(&["--tag"])
            .action(Action::Append)
            .help("a tag; may repeat"),
    );
    let list = p.add_parser("list", SubParser::new().aliases(&["ls"]).help("list notes"));
    list.add_argument(Arg::option(&["-n"]).type_int().default(10).help("how many"));
    p.add_parser("clear", SubParser::new());
    p
}

fn titled_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new(Some("tool"));
    p.add_argument(Arg::positional("src"));
    p.add_subparsers(
        Subparsers::new()
            .title("commands")
            .description("Pick one.")
            .metavar("COMMAND"),
    );
    let run = p.add_parser("run", SubParser::new().help("run it"));
    run.add_argument(Arg::option(&["--fast"]).action(Action::StoreTrue));
    run.set_default("mode", "run");
    p.add_parser("show", SubParser::new().help("show it"))
        .set_default("mode", "show");
    p.set_default("mode", "none");
    p.set_default("extra", 1);
    p
}

fn bare_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new(Some("bare"));
    p.add_subparsers(Subparsers::new());
    p.add_parser("a", SubParser::new());
    p.add_parser("b", SubParser::new());
    p
}

/// A command name wider than every other invocation sets the help column.
fn wide_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new(Some("wide"));
    p.add_subparsers(Subparsers::new().metavar("C"));
    p.add_parser("synchronize", SubParser::new().help("sync all"));
    p.add_parser("go", SubParser::new().help("go"));
    p
}

/// Handlers picked by `set_defaults(func=...)` with no `dest`, as the
/// runtime's guidance has it: the handler's name as a string.
fn handlers_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new(Some("h"));
    p.add_subparsers(Subparsers::new().required(true));
    let add = p.add_parser("add", SubParser::new().help("add one"));
    add.add_argument(Arg::positional("x"));
    add.set_default("func", "cmd_add");
    p.add_parser("rm", SubParser::new())
        .set_default("func", "cmd_rm");
    p
}

/// `set_defaults` before `add_argument`.
fn early_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new(Some("early"));
    p.set_default("n", 5);
    p.set_default("m", 1);
    p.set_default("v", true);
    p.set_default("k", "kept");
    p.add_argument(Arg::option(&["--n"]).type_int());
    p.add_argument(Arg::option(&["--m"]).type_int().default(2));
    p.add_argument(Arg::option(&["-v"]).action(Action::StoreTrue));
    p.add_argument(Arg::option(&["-q"]).default(7).action(Action::StoreTrue));
    p
}

fn sub_builder(name: &str) -> ArgumentParser {
    match name {
        "notes" => notes_parser(),
        "titled" => titled_parser(),
        "bare" => bare_parser(),
        "wide" => wide_parser(),
        "handlers" => handlers_parser(),
        "early" => early_parser(),
        other => panic!("no parser {other}"),
    }
}

/// What the Python probe printed for `parse_args`, from the parser that
/// ended it: `ok k=v ...` or `exit N: <stdout><stderr>`.
fn sub_outcome(p: &ArgumentParser, argv: &[&str]) -> String {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    match p.simulate(&argv) {
        Ok(ns) => format!(
            "ok {}",
            ns.values
                .iter()
                .map(|(k, v)| format!("{k}={}", value_repr(v)))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Err((status, text)) => format!("exit {status}: {text}"),
    }
}

#[test]
fn argparse_commands_usage_and_help_match_cpython() {
    for (name, sub, usage, help) in SUB_HELP {
        let top = sub_builder(name);
        let p = if sub.is_empty() {
            &top
        } else {
            top.subparser(sub).expect(sub)
        };
        assert_eq!(p.format_usage(), *usage, "{name} {sub} usage");
        assert_eq!(p.format_help(), *help, "{name} {sub} help");
    }
}

#[test]
fn argparse_commands_parse_like_cpython() {
    for (name, argv, want) in SUB_PARSE {
        assert_eq!(
            sub_outcome(&sub_builder(name), argv),
            *want,
            "{name} {argv:?}"
        );
    }
    // `try_parse_args` gives the message of the parser that failed.
    let argv: Vec<String> = ["add"].iter().map(|s| s.to_string()).collect();
    assert_eq!(
        notes_parser().try_parse_args(&argv).unwrap_err(),
        "the following arguments are required: text"
    );
}

#[test]
fn argparse_commands_share_the_error_override() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut p = ArgumentParser::new(Some("app"));
    let log = Rc::clone(&seen);
    p.set_error_handler(move |parser, message| {
        log.borrow_mut().push(format!("{}: {message}", parser.prog));
    });
    p.add_subparsers(Subparsers::new().dest("command"));
    let go = p.add_parser("go", SubParser::new());
    go.add_argument(Arg::positional("where"));
    // The command's parser has the override, with its own prog, whether
    // it was made before or after the override was set.
    let sub = p.subparser("go").unwrap();
    assert_eq!(sub.prog, "app go");
    assert!(sub.has_error_handler());
    let mut late = ArgumentParser::new(Some("app"));
    late.add_subparsers(Subparsers::new());
    late.add_parser("go", SubParser::new());
    assert!(!late.subparser("go").unwrap().has_error_handler());
    late.set_error_handler(|_, _| {});
    assert!(late.subparser("go").unwrap().has_error_handler());
    assert!(seen.borrow().is_empty());
}

#[test]
fn help_text_wraps_like_textwrap() {
    for (text, width, want) in WRAP {
        assert_eq!(
            py::argparse::wrap(text, *width),
            *want,
            "{text:?} at {width}"
        );
    }
}

/// `open(p, "w"/"a"/"x")` and `Path.mkdir(parents=, exist_ok=)`: the same
/// calls in the same order as the CPython probe, in a fresh folder with a
/// file `f` and a folder `d`.
#[test]
fn file_changes_match_cpython() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().to_str().unwrap();
    let at = |rel: &str| format!("{base}/{rel}");
    let seen = |r: Result<String, py::PyErr>| {
        r.map_err(|e| (e.class, e.message.replace(&format!("{base}/"), "")))
    };
    let want = |w: &Outcome| {
        w.map(str::to_string)
            .map_err(|(c, m)| (c.to_string(), m.to_string()))
    };
    py::Path::new(&at("f")).rt_write_text("x", None).unwrap();
    py::Path::new(&at("d"))
        .rt_mkdir(false, false, None)
        .unwrap();
    for (rel, mode, expected) in FILE_WRITES {
        let got = py::TextIO::rt_open_write(&at(rel), mode, Some("utf-8"), None)
            .and_then(|f| f.write("one\n"))
            .map(|n| n.to_string());
        assert_eq!(seen(got), want(expected), "{rel} {mode}");
    }
    assert_eq!(
        py::Path::new(&at("a.txt")).read_text(None).unwrap(),
        APPENDED
    );
    for (rel, parents, exist_ok, expected) in MKDIRS {
        let got = py::Path::new(&at(rel))
            .rt_mkdir(*parents, *exist_ok, None)
            .map(|()| String::new());
        assert_eq!(seen(got), want(expected), "{rel} {parents} {exist_ok}");
    }
    // Reading modes are `open`; `rt_open_write` takes only w, a and x.
    let e = py::TextIO::rt_open_write(&at("a.txt"), "r", None, None).unwrap_err();
    assert_eq!(e.class, "ValueError");
}

/// `mode=` as CPython 3.14.9 and 3.12.3 applied it (umask 002 there;
/// 0o700 and 0o711 have no bits a usual umask takes away):
/// `Path.mkdir(mode=0o700)` and `os.mkdir(p, 0o711)` give the folder the
/// mode; with `parents` (and `os.makedirs`) only the last folder gets it,
/// the parents get the default 0o777 under the umask; a folder that exists
/// keeps its bits with `exist_ok`.
#[test]
fn mkdir_mode_matches_cpython() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().to_str().unwrap();
    let at = |rel: &str| format!("{base}/{rel}");
    let bits = |rel: &str| std::fs::metadata(at(rel)).unwrap().permissions().mode() & 0o777;
    std::fs::create_dir(at("plain")).unwrap();
    py::Path::new(&at("d700"))
        .rt_mkdir(false, false, Some(0o700))
        .unwrap();
    assert_eq!(bits("d700"), 0o700);
    py::Path::new(&at("k711"))
        .rt_mkdir(false, false, Some(0o711))
        .unwrap();
    assert_eq!(bits("k711"), 0o711);
    py::Path::new(&at("p/q/r"))
        .rt_mkdir(true, false, Some(0o700))
        .unwrap();
    assert_eq!(bits("p/q/r"), 0o700);
    assert_eq!(bits("p"), bits("plain"));
    assert_eq!(bits("p/q"), bits("plain"));
    py::Path::new(&at("p/q/r"))
        .rt_mkdir(true, true, Some(0o755))
        .unwrap();
    assert_eq!(bits("p/q/r"), 0o700);
    py::Path::new(&at("ddef"))
        .rt_mkdir(false, false, None)
        .unwrap();
    assert_eq!(bits("ddef"), bits("plain"));
}

/// `os.makedirs(p, exist_ok=)` and `os.mkdir(p)` (issue #182): the same
/// calls in the same order as CPython, in a folder with a file `f` and a
/// folder `d`; the errors show the path as written (`a//b/`), and the same
/// folders are there at the end. `mode` is the last folder's, a parent
/// gets the default; a NUL in the path stops.
#[test]
fn os_makedirs_matches_cpython() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().to_str().unwrap();
    let at = |rel: &str| match rel {
        "" => String::new(),
        rel => format!("{base}/{rel}"),
    };
    let seen = |r: Result<(), py::PyErr>| {
        r.map(|()| String::new())
            .map_err(|e| (e.class, e.message.replace(&format!("{base}/"), "")))
    };
    let want = |w: &Outcome| {
        w.map(str::to_string)
            .map_err(|(c, m)| (c.to_string(), m.to_string()))
    };
    std::fs::write(at("f"), "x").unwrap();
    std::fs::create_dir(at("d")).unwrap();
    for (rel, exist_ok, expected) in MAKEDIRS {
        let got = py::folders::rt_makedirs(&at(rel), *exist_ok, None);
        assert_eq!(seen(got), want(expected), "{rel} {exist_ok}");
    }
    for made in MAKEDIRS_MADE {
        assert!(std::path::Path::new(&at(made)).is_dir(), "{made}");
    }
    for (rel, expected) in OS_MKDIRS {
        assert_eq!(
            seen(py::folders::rt_mkdir(&at(rel), None)),
            want(expected),
            "{rel}"
        );
    }
    let bits = |rel: &str| std::fs::metadata(at(rel)).unwrap().permissions().mode() & 0o777;
    py::folders::rt_makedirs(&at("p/q"), false, Some(0o700)).unwrap();
    py::folders::rt_makedirs(&at("p/q"), true, Some(0o711)).unwrap();
    assert_eq!((bits("p"), bits("p/q")), (bits("d"), 0o700));
    let stopped = std::panic::catch_unwind(|| py::folders::rt_makedirs("no\0/x", true, None));
    let text = *stopped.unwrap_err().downcast::<&str>().unwrap();
    assert_eq!(text, "a path with a NUL character is outside rustport v1");
}

/// Issue #256: `os.path` on a path as text.
#[test]
fn os_path_text_matches_cpython() {
    let pair = |[a, b]: &[&str; 2]| (a.to_string(), b.to_string());
    for (path, halves, ext, norm) in OS_PATHS {
        assert_eq!(py::ospath::split(path), pair(halves), "split {path:?}");
        assert_eq!(py::ospath::dirname(path), halves[0], "dirname {path:?}");
        assert_eq!(py::ospath::basename(path), halves[1], "basename {path:?}");
        assert_eq!(py::ospath::splitext(path), pair(ext), "splitext {path:?}");
        assert_eq!(py::ospath::normpath(path), *norm, "normpath {path:?}");
    }
    for (path, parts, joined) in OS_JOINS {
        assert_eq!(py::ospath::join(path, parts), *joined, "{path:?} {parts:?}");
    }
}

/// Issue #256: `os.path` on what is there: files, folders, links that lead
/// somewhere, nowhere and to themselves, a trailing `/`, the empty path.
#[test]
fn os_path_looks_match_cpython() {
    use std::os::unix::{ffi::OsStringExt, fs::symlink};
    use std::panic::AssertUnwindSafe;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().to_str().unwrap();
    let at = |rel: &str| match rel {
        "" | "/" => rel.to_string(),
        rel => format!("{base}/{rel}"),
    };
    std::fs::write(at("f"), "x").unwrap();
    std::fs::create_dir(at("d")).unwrap();
    std::fs::write(at("d/한글.txt"), "가나").unwrap();
    for (link, to) in [
        ("link", "f"),
        ("dlink", "d"),
        ("broken", "gone"),
        ("loop", "loop"),
    ] {
        symlink(to, at(link)).unwrap();
    }
    for (rel, exists, file, folder) in OS_LOOKS {
        let path = at(rel);
        assert_eq!(
            (
                py::ospath::exists(&path),
                py::ospath::is_file(&path),
                py::ospath::is_dir(&path)
            ),
            (*exists, *file, *folder),
            "{rel:?}"
        );
    }
    for (rel, expected) in OS_SIZES {
        let got = py::ospath::env::getsize(&at(rel))
            .map(|n| n.to_string())
            .map_err(|e| (e.class, e.message.replace(&format!("{base}/"), "")));
        let want = expected
            .map(str::to_string)
            .map_err(|(c, m)| (c.to_string(), m.to_string()));
        assert_eq!(got, want, "{rel:?}");
    }
    let cwd = py::ospath::env::getcwd();
    assert_eq!(cwd, std::env::current_dir().unwrap().to_str().unwrap());
    for (path, expected) in OS_ABSPATHS {
        let want = expected.replace("{cwd}", &cwd);
        assert_eq!(py::ospath::env::abspath(path), want, "{path:?}");
    }
    // What Python gives with surrogates, and a folder that is gone.
    let name = std::ffi::OsString::from_vec(b"/caf\xe9".to_vec());
    for (dir, message) in [
        (
            Ok(name.into()),
            "a folder name that is not UTF-8 is outside rustport v1",
        ),
        (
            Err(std::io::ErrorKind::NotFound.into()),
            "a working folder that is gone is outside rustport v1",
        ),
    ] {
        let stopped = std::panic::catch_unwind(AssertUnwindSafe(|| py::ospath::env::text_of(dir)));
        let text = *stopped.unwrap_err().downcast::<&str>().unwrap();
        assert_eq!(text, message);
    }
}

/// Issue #256: which numbers `time.sleep` takes, and that it waits.
#[test]
fn sleep_matches_cpython() {
    for (seconds, expected) in SLEEPS {
        let got = py::time::sleep(*seconds).map(|()| "").map_err(err_of);
        let want = expected.map_err(|(c, m)| (c.to_string(), m.to_string()));
        assert_eq!(got, want, "{seconds:?}");
    }
    let start = std::time::Instant::now();
    py::time::sleep(0.05).unwrap();
    assert!(start.elapsed() >= std::time::Duration::from_millis(50));
    let start = std::time::Instant::now();
    py::time::sleep(1).unwrap();
    assert!(start.elapsed() >= std::time::Duration::from_secs(1));
}

/// On a terminal Python shows a text with a line end or a `\r` in it at once.
#[test]
fn a_text_with_a_carriage_return_does_not_wait() {
    for (text, waits) in [
        ("\r10%", true),
        ("10%\r", true),
        ("a\nb", true),
        ("a\r\n", false),
        ("a\n", false),
        ("a", false),
        ("", false),
    ] {
        assert_eq!(py::line_waits(text), waits, "{text:?}");
    }
}

#[test]
fn file_errors_and_decoding_match_cpython() {
    let e = py::TextIO::open("/nonexistent/x.csv", None, None).unwrap_err();
    assert_eq!(e.class, "FileNotFoundError");
    assert_eq!(e.message, OPEN_MISSING);
    assert_eq!(e.strerror.as_deref(), Some("No such file or directory"));
    assert!(e.is("OSError") && e.is("Exception") && !e.is("ValueError"));
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_str().unwrap();
    let e = py::TextIO::open(d, None, None).unwrap_err();
    assert_eq!(e.class, "IsADirectoryError");
    assert_eq!(
        e.message,
        format!("[Errno 21] Is a directory: {}", py::repr_str(d))
    );
    for (bytes, want) in UTF8_ERRORS {
        let e = py::decode_utf8(bytes).unwrap_err();
        assert_eq!(e.class, "UnicodeDecodeError");
        assert_eq!(e.message, *want, "{bytes:?}");
    }
    // utf-8-sig drops the BOM; the default newline mode reads \r\n as \n.
    let file = dir.path().join("bom.csv");
    std::fs::write(&file, b"\xef\xbb\xbfa,b\r\n1,2\r\n").unwrap();
    let f = file.to_str().unwrap();
    let io = py::TextIO::open(f, Some("utf-8-sig"), None).unwrap();
    assert_eq!(io.read().unwrap(), "a,b\n1,2\n");
    let io = py::TextIO::open(f, Some("utf-8-sig"), Some("")).unwrap();
    assert_eq!(io.readline().unwrap(), "a,b\r\n");
    let path = py::Path::new(f);
    assert_eq!(path.read_text(Some("utf-8")).unwrap(), "\u{feff}a,b\n1,2\n");
    let missing = py::Path::new(&format!("{d}/no/such/file.txt"));
    let e = missing.rt_write_text("x", None).unwrap_err();
    assert_eq!(e.class, "FileNotFoundError");
    assert_eq!(e.strerror_text(), "No such file or directory");
}

#[test]
fn paths_normalize_like_pathlib() {
    for (input, text, name, suffix, stem, parent) in PATHS {
        let p = py::Path::new(input);
        assert_eq!(p.to_string(), *text, "Path({input:?})");
        assert_eq!(p.name(), *name, "Path({input:?}).name");
        assert_eq!(p.suffix(), *suffix, "Path({input:?}).suffix");
        assert_eq!(p.stem(), *stem, "Path({input:?}).stem");
        assert_eq!(p.parent().to_string(), *parent, "Path({input:?}).parent");
    }
}

/// Issue #57: with each `$` written as `\z`, `py::re::search` and
/// `py::re::match_` give the match, span and group spans CPython gave
/// (the same in 3.14.9 and 3.12.3), also before one final newline.
#[test]
fn dollar_patterns_match_like_cpython() {
    for (pattern, func, text, want) in REGEX_DOLLAR {
        let re = regex::Regex::new(&pattern.replace('$', r"\z")).unwrap();
        let got = match *func {
            "search" => py::re::search(&re, text),
            _ => py::re::match_(&re, text),
        };
        let spans: Option<Vec<Option<(usize, usize)>>> =
            got.map(|c| c.iter().map(|m| m.map(|m| (m.start(), m.end()))).collect());
        assert_eq!(spans.as_deref(), *want, "re.{func}({pattern:?}, {text:?})");
    }
}

/// What a translated pattern gives for `text`, in the words of
/// `carried_line` in `cpython_expected.py`.
fn carried_line(
    p: &py::pattern::Pattern,
    names: &[(&str, usize)],
    repeats: bool,
    text: &str,
) -> String {
    let spans = |m: &py::pattern::Match| -> String {
        (0..=m.groups().len())
            .map(|i| format!("({},{})", m.start(i), m.end(i)))
            .collect()
    };
    let one = |m: Option<py::pattern::Match>| m.map_or("-".to_string(), |m| spans(&m));
    let mut parts = vec![
        format!("search {}", one(p.search(text))),
        format!("match {}", one(p.match_(text))),
        format!("fullmatch {}", one(p.fullmatch(text))),
    ];
    if repeats {
        let all = p.finditer(text);
        let groups = all.first().map_or(0, |m| m.groups().len());
        let mut template = "<".to_string();
        (1..=groups).for_each(|i| template += &format!("\\{i},"));
        names
            .iter()
            .for_each(|(n, _)| template += &format!("\\g<{n}>;"));
        template += "\\g<0>\\t>";
        // A group that took no part is `None` in the list split gives, for
        // which the runtime stops.
        let split = |most: usize| {
            let none = all.iter().take(most).any(|m| m.groups().contains(&None));
            if none {
                "stops".to_string()
            } else {
                p.split(text, if most == 1 { 1 } else { 0 }).join("|")
            }
        };
        let shown: Vec<String> = all.iter().map(spans).collect();
        parts.push(format!("all {}", shown.join(" ")));
        parts.push(format!("split {}", split(usize::MAX)));
        parts.push(format!("once {}", split(1)));
        parts.push(format!("sub {}", p.sub(&template, text, 0)));
        parts.push(format!("first {}", p.sub(&template, text, 1)));
    }
    parts.join(" / ")
}

/// Issue #182: a pattern with a `$` that is not MULTILINE, translated by
/// the frontend, gives in every method what CPython's compiled pattern
/// gave, also before one final newline and after an empty match.
#[test]
fn translated_patterns_match_like_cpython() {
    let mut compared = 0;
    for (pattern, rust, names, repeats, cases) in REGEX_CARRIED {
        let p = py::pattern::Pattern::translated(rust, names, *repeats);
        for (text, want) in *cases {
            assert_eq!(
                carried_line(&p, names, *repeats, text),
                *want,
                "{pattern:?} {text:?}"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 16 * 26);
}

/// The rest of the runtime's match object: group names, texts, positions
/// in code points (`가` is one), a function as the replacement, an error
/// it raises, and a negative count.
#[test]
fn translated_patterns_read_groups_and_call_functions() {
    let p =
        py::pattern::Pattern::translated(r"(\p{Nd}+)([a-z])?(?m:$)", &[("n", 1), ("u", 2)], true);
    let m = p.search("가 12\n").unwrap();
    assert_eq!(
        (m.group(0), m.group_named("n"), m.group(2)),
        (Some("12"), Some("12"), None)
    );
    assert_eq!(
        (m.span(0), m.start(m.number("u")), m.string()),
        ((2, 4), -1, "가 12\n")
    );
    assert_eq!(m.groups(), [Some("12".to_string()), None]);
    let dict: Vec<(String, Option<String>)> = m.groupdict().into_iter().collect();
    assert_eq!(
        dict,
        [
            ("n".to_string(), Some("12".to_string())),
            ("u".to_string(), None)
        ]
    );
    assert_eq!(
        p.sub_with(|m| format!("[{}]", m.group(1).unwrap()), "7 8k\n", 0),
        "7 [8]\n"
    );
    assert_eq!(
        p.try_sub_with(
            |m| m.group(2).map(str::to_string).ok_or("no unit"),
            "7\n",
            0
        ),
        Err("no unit")
    );
    assert_eq!(p.subn("x", "7\n", -1), ("7\n".to_string(), 0));
    assert_eq!(p.split("a 7\n", -1), ["a 7\n"]);
    let words = py::pattern::Pattern::translated("([a-z])([a-z])?(?m:$)|,", &[], true);
    assert_eq!(words.findall_groups("a,bc"), [["", ""], ["b", "c"]]);
}

/// Where Python's result is not known the program stops with the words of
/// the other limits, never with another result: a NUL in the text, a
/// character Unicode and `str.isalnum` tell apart next to `\b`, looking
/// again and again for a pattern that may match nothing before it tries
/// more, a replacement escape the runtime does not read.
#[test]
fn translated_patterns_stop_where_python_is_not_followed() {
    use py::pattern::Pattern;
    let stops = |f: &dyn Fn()| -> String {
        let hit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_err();
        let text = hit.downcast_ref::<String>().cloned().unwrap_or_default();
        assert!(text.ends_with("is outside rustport v1"), "{text}");
        text
    };
    let end = Pattern::translated("a(?m:$)", &[], true);
    assert!(stops(&|| drop(end.search("a\0b"))).contains("NUL"));
    let word = Pattern::translated(r"\ba(?m:$)", &[], true);
    assert!(stops(&|| drop(word.search("\u{301}a"))).contains("combining mark"));
    assert!(word.search("é a\n").is_some());
    let ascii = Pattern::translated(r"(?-u:\b)a(?m:$)", &[], true);
    assert!(ascii.search("\u{301}a").is_some());
    let lazy = Pattern::translated("a??(?m:$)", &[], false);
    assert!(lazy.search("a").is_some());
    assert!(stops(&|| drop(lazy.findall("a"))).contains("again and again"));
    for bad in ["\\2", "\\g<x>", "\\g<1", "\\0", "\\101", "\\d", "\\"] {
        stops(&|| drop(end.sub(bad, "b", 0)));
    }
    assert_eq!(end.sub("\\.\\n\\\\", "a", 0), "\\.\n\\");
}

#[test]
fn exception_classes_follow_the_standard_tree() {
    assert!(py::is_subclass("FileNotFoundError", "OSError"));
    assert!(py::is_subclass("json.JSONDecodeError", "ValueError"));
    assert!(py::is_subclass("UnicodeDecodeError", "ValueError"));
    assert!(!py::is_subclass("ValueError", "OSError"));
    assert_eq!(py::PyErr::key_error("a").to_string(), "'a'");
}
