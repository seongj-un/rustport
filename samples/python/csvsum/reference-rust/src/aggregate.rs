//! Reading CSV rows and accumulating per-group statistics (`src/aggregate.py`).

use std::collections::HashMap;

use crate::csv::{CsvError, DictReader};

pub const BLANK_KEY: &str = "(blank)";

/// A problem with the input or output; reported as one line with exit code 1.
#[derive(Debug)]
pub struct CsvSumError(pub String);

/// Statistics of one group. `items` is the `Counter`: sums per item in first-seen order.
#[derive(Debug, Default)]
pub struct GroupStats {
    pub count: usize,
    pub total: f64,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub items: Vec<(String, f64)>,
}

impl GroupStats {
    pub fn add(&mut self, value: f64, item: Option<&str>) {
        self.count += 1;
        self.total += value;
        // Python's min()/max() keep the first argument unless the second is strictly smaller/larger.
        self.minimum = Some(match self.minimum {
            Some(m) if !(value < m) => m,
            _ => value,
        });
        self.maximum = Some(match self.maximum {
            Some(m) if !(value > m) => m,
            _ => value,
        });
        if let Some(item) = item {
            match self.items.iter_mut().find(|(name, _)| name == item) {
                Some((_, sum)) => *sum += value,
                None => self.items.push((item.to_string(), 0.0 + value)),
            }
        }
    }

    pub fn average(&self) -> Option<f64> {
        if self.count > 0 {
            Some(self.total / self.count as f64)
        } else {
            None
        }
    }

    /// `Counter.most_common(1)`: the largest sum, the first-seen item on ties.
    pub fn top_item(&self) -> Option<&str> {
        let mut best: Option<&(String, f64)> = None;
        for entry in &self.items {
            if best.map_or(true, |b| entry.1 > b.1) {
                best = Some(entry);
            }
        }
        best.map(|(name, _)| name.as_str())
    }
}

#[derive(Debug)]
pub struct Summary {
    #[allow(dead_code)]
    pub columns: Vec<String>,
    /// The groups dict, in insertion order.
    pub groups: Vec<(String, GroupStats)>,
    pub overall: GroupStats,
    pub skipped: usize,
}

/// `str.isspace()`: Unicode whitespace plus the ASCII separators U+001C..U+001F.
pub fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.strip()` without arguments.
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

/// `repr(str)`, with `str.isprintable()` approximated by the control, separator
/// and common format characters.
pub fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control()
                || (c.is_whitespace() && c != ' ')
                || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}') =>
            {
                let code = c as u32;
                if code < 0x100 {
                    out.push_str(&format!("\\x{code:02x}"));
                } else if code < 0x10000 {
                    out.push_str(&format!("\\u{code:04x}"));
                } else {
                    out.push_str(&format!("\\U{code:08x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `float(text)`: surrounding whitespace and "_" between digits are allowed.
fn py_float(text: &str) -> Option<f64> {
    let chars: Vec<char> = py_strip(text).chars().collect();
    let mut cleaned = String::with_capacity(chars.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            let between_digits = i > 0
                && i + 1 < chars.len()
                && chars[i - 1].is_ascii_digit()
                && chars[i + 1].is_ascii_digit();
            if !between_digits {
                return None;
            }
        } else {
            cleaned.push(c);
        }
    }
    cleaned.parse::<f64>().ok()
}

pub fn parse_value(raw: &str, column: &str, line: usize) -> Result<f64, CsvSumError> {
    let Some(value) = py_float(raw) else {
        return Err(CsvSumError(format!(
            "line {line}: invalid {column} value {}",
            py_repr(raw)
        )));
    };
    if !value.is_finite() {
        return Err(CsvSumError(format!(
            "line {line}: {column} value must be finite, got {}",
            py_repr(raw)
        )));
    }
    Ok(value)
}

/// Either kind of failure inside `collect`: csv.Error gets the line number prefix.
enum Failure {
    Csv(CsvError),
    Data(CsvSumError),
}

impl From<CsvError> for Failure {
    fn from(err: CsvError) -> Self {
        Failure::Csv(err)
    }
}

impl From<CsvSumError> for Failure {
    fn from(err: CsvSumError) -> Self {
        Failure::Data(err)
    }
}

pub fn summarize(
    text: &str,
    group_by: &str,
    value_col: &str,
    item_col: Option<&str>,
) -> Result<Summary, CsvSumError> {
    let mut reader = DictReader::new(text);
    match collect(&mut reader, group_by, value_col, item_col) {
        Ok(summary) => Ok(summary),
        Err(Failure::Data(err)) => Err(err),
        Err(Failure::Csv(err)) => Err(CsvSumError(format!("line {}: {}", reader.line_num, err.0))),
    }
}

fn collect(
    reader: &mut DictReader<'_>,
    group_by: &str,
    value_col: &str,
    item_col: Option<&str>,
) -> Result<Summary, Failure> {
    // `if item_col` in Python: an empty column name counts as not given.
    let item_col = item_col.filter(|c| !c.is_empty());
    let Some(fieldnames) = reader.fieldnames()? else {
        return Err(CsvSumError("input is empty (no header row)".to_string()).into());
    };
    let mut wanted = vec![group_by, value_col];
    wanted.extend(item_col);
    if let Some(missing) = wanted
        .iter()
        .find(|name| !fieldnames.iter().any(|f| f == *name))
    {
        return Err(CsvSumError(format!(
            "unknown column {}; available: {}",
            py_repr(missing),
            fieldnames.join(", ")
        ))
        .into());
    }

    let mut groups: Vec<(String, GroupStats)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut overall = GroupStats::default();
    let mut skipped = 0;
    while let Some(row) = reader.next_row()? {
        if row.is_ragged() {
            let expected = reader.fieldnames()?.map_or(0, |names| names.len());
            return Err(CsvSumError(format!(
                "line {}: expected {expected} fields",
                reader.line_num
            ))
            .into());
        }
        let raw = py_strip(row.get(value_col).unwrap_or_default());
        if raw.is_empty() {
            skipped += 1;
            continue;
        }
        let value = parse_value(raw, value_col, reader.line_num)?;
        let key = match py_strip(row.get(group_by).unwrap_or_default()) {
            "" => BLANK_KEY,
            key => key,
        };
        let item = item_col.map(|col| py_strip(row.get(col).unwrap_or_default()));
        let slot = *index.entry(key.to_string()).or_insert_with(|| {
            groups.push((key.to_string(), GroupStats::default()));
            groups.len() - 1
        });
        groups[slot].1.add(value, item);
        overall.add(value, item);
    }
    Ok(Summary {
        columns: fieldnames,
        groups,
        overall,
        skipped,
    })
}
