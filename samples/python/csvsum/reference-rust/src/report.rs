//! Ordering the groups and rendering the summary as a text table or JSON (`src/report.py`).

use std::cmp::Ordering;

use crate::aggregate::{py_isspace, GroupStats, Summary};
use crate::Args;

/// `sorted(SORT_KEYS)`: the accepted `--sort` values.
pub const SORT_KEYS: [&str; 4] = ["avg", "count", "name", "total"];
const NUMERIC_COLUMNS: std::ops::Range<usize> = 1..6;

type Group = (String, GroupStats);

/// Every order breaks ties by the group name, so the output never depends on input order.
pub fn sort_groups<'a>(groups: &'a [Group], order: &str) -> Vec<&'a Group> {
    let mut sorted: Vec<&Group> = groups.iter().collect();
    sorted.sort_by(|(name_a, a), (name_b, b)| {
        // Python sorts on (-value, name); larger values come first.
        let first = match order {
            "total" => b.total.partial_cmp(&a.total),
            "count" => Some(b.count.cmp(&a.count)),
            "avg" => b.average().partial_cmp(&a.average()),
            _ => Some(Ordering::Equal),
        };
        first
            .unwrap_or(Ordering::Equal)
            .then_with(|| name_a.cmp(name_b))
    });
    sorted
}

/// `f"{value:,.2f}"`, or "-" for None.
fn money(value: Option<f64>) -> String {
    let Some(value) = value else {
        return "-".to_string();
    };
    let fixed = format!("{value:.2}");
    let (sign, digits) = match fixed.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", fixed.as_str()),
    };
    let (int_part, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let mut grouped = String::new();
    for (i, digit) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}{grouped}.{frac}")
}

/// `round(value, 2)`: correctly rounded like the "{:.2f}" text, then read back.
fn round2(value: f64) -> f64 {
    format!("{value:.2}").parse().unwrap_or(value)
}

fn rounded(value: Option<f64>) -> Option<f64> {
    value.map(round2)
}

/// `if args.item:` — an empty column name counts as not given.
fn item_col(args: &Args) -> Option<&str> {
    args.item.as_deref().filter(|c| !c.is_empty())
}

fn stats_cells(label: &str, stats: &GroupStats, item_col: Option<&str>) -> Vec<String> {
    let mut cells = vec![
        label.to_string(),
        stats.count.to_string(),
        money(Some(stats.total)),
        money(stats.average()),
        money(stats.minimum),
        money(stats.maximum),
    ];
    if item_col.is_some() {
        // `stats.top_item or "-"`: None and "" both become "-".
        let top = stats.top_item().filter(|t| !t.is_empty()).unwrap_or("-");
        cells.push(top.to_string());
    }
    cells
}

pub fn render_text(summary: &Summary, groups: &[&Group], args: &Args) -> String {
    let item = item_col(args);
    let mut header: Vec<String> = [
        args.group_by.as_str(),
        "count",
        "total",
        "average",
        "min",
        "max",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(item) = item {
        header.push(format!("top {item}"));
    }
    let body: Vec<Vec<String>> = groups
        .iter()
        .map(|(key, stats)| stats_cells(key, stats, item))
        .collect();
    let footer = stats_cells("TOTAL", &summary.overall, item);

    let table: Vec<&Vec<String>> = std::iter::once(&header)
        .chain(&body)
        .chain([&footer])
        .collect();
    let widths: Vec<usize> = (0..header.len())
        .map(|i| {
            table
                .iter()
                .map(|row| row[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();

    let line = |cells: &Vec<String>| -> String {
        let parts: Vec<String> = cells
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(i, (cell, &width))| {
                if NUMERIC_COLUMNS.contains(&i) {
                    format!("{cell:>width$}")
                } else {
                    format!("{cell:<width$}")
                }
            })
            .collect();
        parts.join("  ").trim_end_matches(py_isspace).to_string()
    };

    let rule = widths
        .iter()
        .map(|&w| "-".repeat(w))
        .collect::<Vec<_>>()
        .join("  ");
    let mut lines = vec![line(&header), rule.clone()];
    lines.extend(body.iter().map(line));
    lines.push(rule);
    lines.push(line(&footer));
    if summary.skipped > 0 {
        let plural = if summary.skipped == 1 { "row" } else { "rows" };
        lines.push(format!(
            "skipped {} {plural} with an empty {}",
            summary.skipped, args.value
        ));
    }
    lines.join("\n") + "\n"
}

/// The JSON values csvsum writes, objects keeping insertion order like dict.
enum Json {
    Null,
    Int(usize),
    Float(f64),
    Str(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn float_or_null(value: Option<f64>) -> Json {
        value.map_or(Json::Null, Json::Float)
    }
}

/// `repr(float)`: shortest round-trip digits, ".0" on whole numbers, and
/// exponents written as "e+16"/"e-05" outside 1e-4 <= |x| < 1e16.
fn float_repr(value: f64) -> String {
    let text = format!("{value:?}");
    match text.split_once('e') {
        None => text,
        Some((mantissa, exp)) => {
            let (sign, digits) = match exp.strip_prefix('-') {
                Some(d) => ('-', d),
                None => ('+', exp),
            };
            format!("{mantissa}e{sign}{digits:0>2}")
        }
    }
}

/// json's string encoder with ensure_ascii=False.
fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `json.dumps(value, indent=2)`.
fn dump(value: &Json, level: usize, out: &mut String) {
    let pad = |n: usize| "  ".repeat(n);
    match value {
        Json::Null => out.push_str("null"),
        Json::Int(n) => out.push_str(&n.to_string()),
        Json::Float(f) => out.push_str(&float_repr(*f)),
        Json::Str(s) => push_json_str(out, s),
        Json::List(items) if items.is_empty() => out.push_str("[]"),
        Json::Object(fields) if fields.is_empty() => out.push_str("{}"),
        Json::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                out.push_str(&pad(level + 1));
                dump(item, level + 1, out);
            }
            out.push('\n');
            out.push_str(&pad(level));
            out.push(']');
        }
        Json::Object(fields) => {
            out.push('{');
            for (i, (key, item)) in fields.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                out.push_str(&pad(level + 1));
                push_json_str(out, key);
                out.push_str(": ");
                dump(item, level + 1, out);
            }
            out.push('\n');
            out.push_str(&pad(level));
            out.push('}');
        }
    }
}

fn stats_json(stats: &GroupStats, item_col: Option<&str>) -> Vec<(String, Json)> {
    let mut data = vec![
        ("count".to_string(), Json::Int(stats.count)),
        ("total".to_string(), Json::Float(round2(stats.total))),
        (
            "average".to_string(),
            Json::float_or_null(rounded(stats.average())),
        ),
        (
            "min".to_string(),
            Json::float_or_null(rounded(stats.minimum)),
        ),
        (
            "max".to_string(),
            Json::float_or_null(rounded(stats.maximum)),
        ),
    ];
    if item_col.is_some() {
        let top = stats
            .top_item()
            .map_or(Json::Null, |t| Json::Str(t.to_string()));
        data.push(("top".to_string(), top));
    }
    data
}

pub fn render_json(summary: &Summary, groups: &[&Group], args: &Args) -> String {
    let item = item_col(args);
    let group_list = groups
        .iter()
        .map(|(key, stats)| {
            let mut fields = vec![("key".to_string(), Json::Str(key.clone()))];
            fields.extend(stats_json(stats, item));
            Json::Object(fields)
        })
        .collect();
    let payload = Json::Object(vec![
        ("group_by".to_string(), Json::Str(args.group_by.clone())),
        ("value".to_string(), Json::Str(args.value.clone())),
        ("sort".to_string(), Json::Str(args.sort.clone())),
        ("rows".to_string(), Json::Int(summary.overall.count)),
        ("skipped".to_string(), Json::Int(summary.skipped)),
        ("groups".to_string(), Json::List(group_list)),
        (
            "overall".to_string(),
            Json::Object(stats_json(&summary.overall, item)),
        ),
    ]);
    let mut out = String::new();
    dump(&payload, 0, &mut out);
    out.push('\n');
    out
}
