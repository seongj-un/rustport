//! The JavaScript runtime against Node: every expected value comes from
//! `expected.rs`, which `node_expected.mjs` wrote with the server's Node
//! (run it again after changing an input there).

use super::runtime_js_tests as js;

include!("expected.rs");
include!("expected_locale.rs");
include!("expected_log.rs");
include!("expected_path.rs");

/// Every `JSON.parse` input: the value printed back by `JSON.stringify`,
/// or V8's `SyntaxError` message, word for word (issue #25).
#[test]
fn json_parse_matches_v8() {
    for (input, want) in JSON_PARSE {
        let got = js::json_parse(input).map(|v| js::json_stringify(&v, 0));
        match (&got, want) {
            (Ok(text), Ok(want)) => assert_eq!(text, want, "{input:?}"),
            (Err(e), Err(want)) => {
                assert_eq!(e.name, "SyntaxError", "{input:?}");
                assert_eq!(e.message, *want, "{input:?}");
            }
            _ => panic!("{input:?}: got {got:?}, Node {want:?}"),
        }
    }
}

/// Issue #52: a cut that splits a surrogate pair gives the bytes Node
/// writes to stdout or a file (the lone half as U+FFFD), not a stop; the
/// `JSON.parse` errors around one are in `JSON_PARSE` above.
#[test]
fn lone_surrogate_halves_print_as_node_writes_them() {
    let hex = |s: &str| s.bytes().map(|b| format!("{b:02x}")).collect::<String>();
    for (name, want) in LONE_SURROGATE_BYTES {
        let got = match *name {
            "slice" => js::slice("가가가\u{1F600}", 0.0, Some(4.0)),
            "slice.start" => js::slice("\u{1F600}x", 1.0, None),
            "pad_start" => js::pad_start("x", 2, "\u{1F600}"),
            "pad_end" => js::pad_end("ab", 5, "\u{1F600}"),
            "json_escape" => match js::json_parse("\"\\ud83d\"").unwrap() {
                serde_json::Value::String(s) => s,
                other => panic!("{other:?}"),
            },
            other => panic!("no case {other}"),
        };
        assert_eq!(hex(&got), *want, "{name}");
    }
}

/// Issue #31: nesting past `JSON_MAX_DEPTH` is a `RangeError` the program
/// can catch (100,000 levels aborted the process before); within it, a
/// value parses, prints and is freed. Converted crates are release builds
/// on the 8 MiB main thread, where 5000 levels of parse, both stringify
/// forms and drop need between 2 and 4 MiB (measured); this unoptimized
/// test build takes several times that per level, hence the larger stack.
#[test]
fn json_depth_is_capped_with_a_range_error() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let max = js::JSON_MAX_DEPTH;
            let arrays = |n: usize| "[".repeat(n) + &"]".repeat(n);
            for n in [100_000, max + 1] {
                let e = js::json_parse(&arrays(n)).unwrap_err();
                assert_eq!(
                    (e.name.as_str(), e.message.as_str()),
                    ("RangeError", "Maximum call stack size exceeded"),
                    "{n}"
                );
            }
            // Deep text that fails for another reason still says why.
            let e = js::json_parse(&("[".repeat(max) + "x")).unwrap_err();
            assert_eq!(e.name, "SyntaxError");
            let objects = "{\"a\":".repeat(max) + "1" + &"}".repeat(max);
            // Exactly `max` levels each (a `[]` in the middle would be one more).
            let mixed = "[{\"0\":".repeat(max / 2) + "1" + &"}]".repeat(max / 2);
            for text in [arrays(max), objects, mixed] {
                let value = js::json_parse(&text).unwrap();
                assert_eq!(js::json_stringify(&value, 0), text);
                assert!(js::json_stringify(&value, 2).len() > text.len());
                // `console.log` of it, which shows the first levels.
                let shown = js::format_log(&[js::Shown::from(value)]);
                let cut = ["[Array]", "[Object]"];
                assert!(cut.iter().any(|name| shown.contains(name)), "{shown}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Integers that a double holds stay integers (so `as_i64` works); the
/// rest are doubles, as JavaScript numbers.
#[test]
fn json_parse_keeps_exact_integers() {
    let v = js::json_parse("[7, -0, 9007199254740992, 9007199254740993, 1.5]").unwrap();
    assert_eq!(v[0].as_i64(), Some(7));
    assert_eq!(v[1].as_i64(), Some(0));
    assert_eq!(v[2].as_i64(), Some(9_007_199_254_740_992));
    assert_eq!(v[3].as_i64(), None);
    assert_eq!(v[3].as_f64(), Some(9_007_199_254_740_992.0));
    assert_eq!(v[4].as_f64(), Some(1.5));
}

/// Runs one scenario of `OBJECT_ORDER` on a `js::Object`.
fn run(ops: &[&str]) -> js::Object {
    let mut o = js::Object::new();
    for op in ops {
        let (word, rest) = op.split_once(' ').unwrap();
        match word {
            "set" => {
                let (key, value) = rest.split_once(' ').unwrap();
                let value: serde_json::Value = serde_json::from_str(value).unwrap();
                o.set(key, &value);
            }
            "delete" => {
                o.delete(rest);
            }
            "spread" => {
                let value: serde_json::Value = serde_json::from_str(rest).unwrap();
                o.spread(&value);
            }
            "under" => {
                let value: serde_json::Value = serde_json::from_str(rest).unwrap();
                let mut under = js::Object::from_value(&value);
                under.spread(&o);
                o = under;
            }
            _ => panic!("unknown operation {op}"),
        }
    }
    o
}

/// Key order after sets, deletes and spreads, as Node printed it (issue
/// #27): a spread key keeps its place, a new key goes last, array indexes
/// come first.
#[test]
fn objects_keep_javascript_key_order() {
    for (ops, want) in OBJECT_ORDER {
        let o = run(ops);
        assert_eq!(js::json_stringify(&o, 0), *want, "{ops:?}");
        let keys: Vec<String> = serde_json::from_str::<serde_json::Value>(want)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(o.keys(), keys, "{ops:?}");
    }
    // A JSON value built in code, not parsed: printing still puts array
    // indexes first, ascending, as `JSON.stringify` does.
    let built = serde_json::json!({"b": 1, "10": 2, "2": {"z": 0, "0": 1}});
    assert_eq!(
        js::json_stringify(&built, 0),
        r#"{"2":{"0":1,"z":0},"10":2,"b":1}"#
    );
}

/// A struct spreads its fields in declaration order, skipped `None`
/// fields left out, and new keys follow.
#[test]
fn a_struct_spreads_in_field_order() {
    #[derive(serde::Serialize)]
    struct Item {
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        time: Option<String>,
        tags: Vec<String>,
    }
    let item = Item {
        title: "m".into(),
        time: Some("14:00".into()),
        tags: vec![],
    };
    let mut o = js::Object::from_value(&item);
    o.set("start", "s");
    o.set("title", "n");
    assert_eq!(
        js::json_stringify(&o, 0),
        r#"{"title":"n","time":"14:00","tags":[],"start":"s"}"#
    );
    let bare = js::Object::from_value(&Item { time: None, ..item });
    assert_eq!(bare.keys(), ["title", "tags"]);
    assert!(js::Object::from_value(&5).is_empty());
    assert_eq!(o.get("start"), Some(&serde_json::json!("s")));
    assert!(o.has("tags") && !o.has("end"));
}

fn same(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a == b
}

/// `Date.UTC` with every argument, as Node computed it (issue #27).
#[test]
fn date_utc_matches_node() {
    for (args, want) in DATE_UTC {
        let [y, m, d, h, mi, s, ms] = *args;
        let got = js::date_utc(y, m, d, h, mi, s, ms);
        assert!(same(got, *want), "{args:?}: {got} != {want}");
    }
}

/// `new Date(ms)`: the time value, the UTC getters and `toISOString`, as
/// Node gave them, invalid dates included.
#[test]
fn dates_match_node() {
    for (ms, time, getters, iso) in DATE_FROM_MS {
        let d = js::Date::from_ms(*ms);
        assert!(same(d.get_time(), *time), "{ms}: {}", d.get_time());
        let got = [
            d.get_utc_full_year(),
            d.get_utc_month(),
            d.get_utc_date(),
            d.get_utc_day(),
            d.get_utc_hours(),
            d.get_utc_minutes(),
            d.get_utc_seconds(),
            d.get_utc_milliseconds(),
        ];
        for (g, w) in got.iter().zip(getters) {
            assert!(same(*g, *w), "{ms}: {got:?} != {getters:?}");
        }
        let iso_got = d
            .to_iso_string()
            .map_err(|e| format!("{}: {}", e.name, e.message));
        assert_eq!(iso_got.as_deref().map_err(String::as_str), *iso, "{ms}");
    }
}

/// What `f` answers, or `None` when it stops the program with the "outside
/// rustport v1" message.
fn or_outside_v1<T>(f: impl FnOnce() -> T) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => Some(value),
        Err(panic) => {
            let message = panic.downcast_ref::<String>().cloned().unwrap_or_default();
            assert!(message.ends_with("is outside rustport v1"), "{message:?}");
            None
        }
    }
}

/// The options of `COMPARE`, in its order.
const COMPARE_OPTIONS: [(bool, &str); 5] = [
    (false, "variant"),
    (false, "accent"),
    (false, "base"),
    (true, "variant"),
    (true, "base"),
];

/// Characters whose order against a number is not known: with `numeric`
/// they stop the program.
fn has_digit_form(s: &str) -> bool {
    s.contains(['¹', '²', '³', '¼', '½', '¾'])
}

/// `localeCompare` of every pair of ASCII and Latin-1 characters, by the
/// order Node sorts them in and its answer for each two neighbours (issue
/// #183).
#[test]
fn locale_compare_orders_latin_1_as_node_does() {
    assert_eq!(COLLATION.len(), 256);
    for (at, (sensitivity, i)) in [("variant", 0), ("accent", 1), ("base", 2)]
        .into_iter()
        .enumerate()
    {
        assert_eq!(at, i);
        for (first, (a, _)) in COLLATION.iter().enumerate() {
            // Smaller as soon as one step on the way is.
            let mut want = 0.0;
            for last in first + 1..COLLATION.len() {
                want = f64::min(want, f64::from(COLLATION[last - 1].1[i]));
                let b = COLLATION[last].0;
                let got = js::locale_compare_with(a, b, false, sensitivity);
                assert_eq!(got, want, "{a:?} {b:?} {sensitivity}");
                assert_eq!(
                    js::locale_compare_with(b, a, false, sensitivity),
                    0.0 - want
                );
            }
        }
    }
}

/// Whole words: letters first, then accents, then case, over the whole
/// word; control characters have no weight; `æ`, `ß` and `½` are several
/// letters; Hangul syllables; numbers by value.
#[test]
fn locale_compare_of_words_matches_node() {
    for (a, b, want) in COMPARE {
        for ((numeric, sensitivity), want) in COMPARE_OPTIONS.into_iter().zip(want) {
            let got = or_outside_v1(|| js::locale_compare_with(a, b, numeric, sensitivity));
            let known = !(numeric && (has_digit_form(a) || has_digit_form(b)));
            let want = known.then_some(f64::from(*want));
            assert_eq!(got, want, "{a:?} {b:?} numeric {numeric} {sensitivity}");
        }
        assert_eq!(js::locale_compare(a, b), f64::from(want[0]), "{a:?} {b:?}");
    }
    let [words, sorted, sorted_by_base] = SORTED else {
        panic!("three lists");
    };
    let mut got = words.to_vec();
    got.sort_by(|a, b| js::ordering(js::locale_compare(a, b)));
    assert_eq!(got, *sorted);
    // Words that are equal without accents and case keep their order.
    let mut got = words.to_vec();
    got.sort_by(|a, b| js::ordering(js::locale_compare_with(a, b, false, "base")));
    assert_eq!(got, *sorted_by_base);
}

/// A character whose order is not known stops the program, also one that
/// comes after the first difference; equal strings are equal whatever they
/// hold.
#[test]
fn locale_compare_stops_on_characters_it_does_not_know() {
    for (a, b) in [
        ("a", "ā"),
        ("abc", "bž"),
        ("e\u{301}", "é"),
        ("ㄱ", "가"),
        ("漢", "字"),
        ("a—b", "a"),
        ("\u{2044}", "1"),
        ("😀", "a"),
    ] {
        assert_eq!(or_outside_v1(|| js::locale_compare(a, b)), None, "{a} {b}");
        assert_eq!(or_outside_v1(|| js::locale_compare(b, a)), None, "{b} {a}");
        assert_eq!(js::locale_compare(a, a), 0.0);
    }
    let numeric = |a: &str, b: &str| or_outside_v1(|| js::locale_compare_with(a, b, true, "base"));
    assert_eq!(numeric("a2", "a10"), Some(-1.0));
    assert_eq!(numeric("a02", "A2"), Some(0.0));
    let (long, longer) = ("9".repeat(254), format!("1{}", "0".repeat(254)));
    assert_eq!(numeric(&long, "1"), Some(1.0));
    assert_eq!(numeric(&longer, "1"), None);
    assert_eq!(numeric("x²", "x"), None);
    assert_eq!(js::locale_compare("x²", "x"), 1.0);
}

/// `String(n)` where two shortest forms are equally near `n`
/// (2030270530000000.25): the one with the even digit, as JavaScript does.
#[test]
fn numbers_with_two_shortest_forms_print_the_even_one() {
    for (n, want) in SHORTEST {
        assert_eq!(js::number_to_string(*n), *want);
    }
    assert_eq!(
        js::number_to_string(2030270530000000.0 + 0.25),
        "2030270530000000.2"
    );
    assert_eq!(
        js::number_to_string(2030270530000000.0 + 0.75),
        "2030270530000000.8"
    );
    // The even form of 2^-24 reads back as another number.
    assert_eq!(
        js::number_to_string(2_f64.powi(-24)),
        "5.960464477539063e-8"
    );
}

/// Numbers in `en-US`: grouping, halves of the printed number (`1.005` to
/// two digits is `1.01`, where `toFixed` says `1.00`), `-0`, the option
/// errors.
#[test]
fn numbers_in_en_us_match_node() {
    for (n, min, max, want) in FORMAT {
        let got = js::to_locale_string_with(*n, *min, *max).map_err(|e| e.to_string());
        assert_eq!(
            got.as_deref().map_err(String::as_str),
            *want,
            "{n:?} {min:?} {max:?}"
        );
        if min.is_none() && max.is_none() {
            assert_eq!(Ok(js::to_locale_string(*n).as_str()), *want, "{n:?}");
        }
    }
    assert_eq!(js::to_locale_string(1234567.891), "1,234,567.891");
    assert_eq!(js::to_locale_string(-1234567.891), "-1,234,567.891");
    // `String(2 ** -24)` is 5.960464477539063e-8.
    let small = |max| js::to_locale_string_with(2_f64.powi(-24), None, Some(max)).unwrap();
    assert_eq!(small(23.0), "0.00000005960464477539063");
    assert_eq!(small(22.0), "0.0000000596046447753906");
    assert_eq!(js::to_fixed(1.005, 2), "1.00");
}

/// `Date.parse`: the same texts are dates, the same ones are not (`NaN`),
/// and one that needs the local time zone stops the program.
#[test]
fn date_texts_match_node() {
    let mut local = 0;
    for (text, want) in DATE_PARSE {
        let got = or_outside_v1(|| js::date_parse(text));
        match (got, want) {
            (Some(got), Some(want)) => assert!(same(got, *want), "{text:?}: {got} != {want}"),
            _ => assert!(
                got.is_none() && want.is_none(),
                "{text:?}: {got:?} {want:?}"
            ),
        }
        local += usize::from(want.is_none());
    }
    assert!(local > 20 && local < DATE_PARSE.len() / 2, "{local}");
    let stop = std::panic::catch_unwind(|| js::date_parse("2024-01-05T10:20"));
    let message = *stop.unwrap_err().downcast::<String>().unwrap();
    assert_eq!(
        message,
        "a date without a time zone, which needs the local one (\"2024-01-05T10:20\"), is outside rustport v1"
    );
}

/// Issue #266: `node:path` word for word, where `std::path` differs (`..`,
/// an absolute second part, `//`, a name that starts with a dot).
#[test]
fn paths_match_node() {
    for (path, normal, dir, base, ext, [root, in_dir, in_base, in_ext, name], absolute) in PATHS {
        assert_eq!(js::path_normalize(path), *normal, "normalize {path:?}");
        assert_eq!(js::path_dirname(path), *dir, "dirname {path:?}");
        assert_eq!(js::path_basename(path), *base, "basename {path:?}");
        assert_eq!(js::path_extname(path), *ext, "extname {path:?}");
        assert_eq!(js::path_is_absolute(path), *absolute, "{path:?}");
        let parts = js::PathParts {
            root: root.to_string(),
            dir: in_dir.to_string(),
            base: in_base.to_string(),
            ext: in_ext.to_string(),
            name: name.to_string(),
        };
        assert_eq!(js::path_parse(path), parts, "parse {path:?}");
    }
    for (path, suffix, want) in BASENAME_WITHOUT {
        let got = js::path_basename_without(path, suffix);
        assert_eq!(got, *want, "basename {path:?} {suffix:?}");
    }
    let cwd = || "/work/app".to_string();
    for (parts, join, resolve) in JOINS {
        assert_eq!(js::path_join(parts), *join, "join {parts:?}");
        let got = js::path_resolve_from(cwd, parts);
        assert_eq!(got, *resolve, "resolve {parts:?}");
    }
    for (from, to, want) in RELATIVE {
        let got = js::path_relative_from(cwd, from, to);
        assert_eq!(got, *want, "relative {from:?} {to:?}");
    }
    for ([root, dir, base, ext, name], want) in FORMATS {
        let parts = js::PathParts {
            root: root.to_string(),
            dir: dir.to_string(),
            base: base.to_string(),
            ext: ext.to_string(),
            name: name.to_string(),
        };
        assert_eq!(js::path_format(&parts), *want, "format {parts:?}");
    }
}

/// `process.cwd()` and `os.homedir()` of this test's own process.
#[test]
fn the_folder_and_the_home_are_those_of_the_process() {
    let here = std::env::current_dir().unwrap();
    assert_eq!(js::cwd(), here.to_str().unwrap());
    assert_eq!(js::path_resolve(&["a", "../b"]), format!("{}/b", js::cwd()));
    assert_eq!(js::path_relative("", "x/y"), "x/y");
    if let Some(home) = std::env::var_os("HOME") {
        assert_eq!(js::homedir(), home.to_str().unwrap());
    }
}

/// An argument in [`LOGS`], as `node_log.mjs` writes it.
fn shown(value: &serde_json::Value) -> js::Shown {
    let fields = |list: &serde_json::Value| -> Vec<(String, js::Shown)> {
        let fields = list.as_array().unwrap().iter();
        let field = |f: &serde_json::Value| (f[0].as_str().unwrap().to_string(), shown(&f[1]));
        fields.map(field).collect()
    };
    let text = |i: usize| value[i].as_str().unwrap();
    match text(0) {
        "undefined" => js::Shown::undefined(),
        "null" => js::Shown::null(),
        "boolean" => js::Shown::from(value[1].as_bool().unwrap()),
        "number" => js::Shown::from(text(1).parse::<f64>().unwrap()),
        "text" => js::Shown::from(text(1)),
        "date" => js::Shown::from(js::Date::from_ms(value[1].as_f64().unwrap_or(f64::NAN))),
        "array" => js::Shown::array(value[1].as_array().unwrap().iter().map(shown).collect()),
        "object" => {
            let fields = fields(&value[1]);
            let fields = fields.iter().map(|(k, v)| (&**k, v.clone()));
            js::Shown::object(fields.collect())
        }
        "class" => {
            let fields = fields(&value[2]);
            let fields = fields.iter().map(|(k, v)| (&**k, v.clone()));
            js::Shown::class(text(1), fields.collect())
        }
        kind => panic!("no kind {kind}"),
    }
}

/// Issue #268: `console.log` of several arguments, objects and arrays gives
/// Node's text to the character: the 72 columns of a line, the columns of a
/// long array, two levels of depth, 100 items, the quotes and escapes.
#[test]
fn printed_values_match_node() {
    for (args, want) in LOGS {
        let values: serde_json::Value = serde_json::from_str(args).unwrap();
        let values: Vec<js::Shown> = values.as_array().unwrap().iter().map(shown).collect();
        assert_eq!(js::format_log(&values), *want, "{args}");
    }
}

/// What the crate holds becomes a [`js::Shown`] without a detour; a format
/// (`%s`), a very long text and a character of unknown width end the
/// program instead of printing something else than Node.
#[test]
fn printed_values_are_made_from_what_the_crate_holds() {
    let mut object = js::Object::new();
    object.set("b", &1);
    object.set("2", &"x");
    let name = "ab".to_string();
    let json = serde_json::json!({"rows": [1, 2.5, null, true, "t"], "none": {}});
    let values = [
        js::Shown::from(&name),
        js::Shown::from(name.clone()),
        js::Shown::from(name.len()),
        js::Shown::from(-1i32),
        js::Shown::from(7u32),
        js::Shown::from(object),
        js::Shown::from(json),
    ];
    assert_eq!(
        js::format_log(&values),
        "ab ab 2 -1 7 { '2': 'x', b: 1 } { rows: [ 1, 2.5, null, true, 't' ], none: {} }"
    );
    let text = |s: &str| js::Shown::from(s);
    let long = "x".repeat(10_001);
    let odd: Vec<js::Shown> = (0..7).map(|_| text("\u{0e01}")).collect();
    for (values, why) in [
        (
            vec![text("%s: %d"), text("a")],
            "console.log with the format \"%s: %d\"",
        ),
        (
            vec![text("100%%"), text("a")],
            "console.log with the format \"100%%\"",
        ),
        (
            vec![js::Shown::array(vec![text(&long)])],
            "a text of more than 10000 characters in a printed value",
        ),
        (
            vec![js::Shown::array(odd)],
            "a printed array with the character U+0E01",
        ),
    ] {
        let stop = std::panic::catch_unwind(|| js::format_log(&values)).unwrap_err();
        let message = stop.downcast_ref::<String>().unwrap();
        assert_eq!(*message, format!("{why} is outside rustport v1"));
    }
    assert_eq!(js::format_log(&[text("%s")]), "%s");
    assert_eq!(js::format_log(&[text(&long)]), long);
}
