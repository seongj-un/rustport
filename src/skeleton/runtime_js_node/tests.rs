//! The JavaScript runtime against Node: every expected value comes from
//! `expected.rs`, which `node_expected.mjs` wrote with the server's Node
//! (run it again after changing an input there).

use super::runtime_js_tests as js;

include!("expected.rs");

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
                drop(value);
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

/// `String(n)` where two shortest forms are equally near `n`
/// (2030270530000000.25): the one with the even digit, as JavaScript does.
#[test]
fn numbers_with_two_shortest_forms_print_the_even_one() {
    assert_eq!(
        js::number_to_string(2030270530000000.0 + 0.25),
        "2030270530000000.2"
    );
    assert_eq!(
        js::number_to_string(2030270530000000.0 + 0.75),
        "2030270530000000.8"
    );
}
