//! Text helpers for one-line messages and report excerpts.

use std::path::Path;
use std::time::Duration;

/// Replaces control characters (newline, tab, escape ...) with visible
/// escapes, so a value from outside cannot break a one-line message.
pub fn escape_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// A path for a one-line message.
pub fn show_path(path: &Path) -> String {
    escape_controls(&path.to_string_lossy())
}

/// One line of program output for a report: invalid UTF-8 replaced, control
/// characters escaped, at most `max` characters. A line without its final
/// `\n` is marked, so two lines that differ only there do not look the same.
pub fn excerpt(line: &[u8], max: usize) -> String {
    let (body, ended) = match line.strip_suffix(b"\n") {
        Some(body) => (body, true),
        None => (line, false),
    };
    let text = String::from_utf8_lossy(body);
    let mut out = String::from("\"");
    for (count, c) in text.chars().enumerate() {
        if count == max {
            out.push_str("...");
            break;
        }
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out.push('"');
    if !ended {
        out.push_str(" (줄바꿈 없음)");
    }
    out
}

/// Milliseconds with three decimals, as written in the JSON report.
pub fn millis(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 1_000_000.0).round() / 1000.0
}

/// `12.3ms`, for text reports.
pub fn format_millis(duration: Duration) -> String {
    format!("{:.1}ms", duration.as_secs_f64() * 1000.0)
}

/// The last `max_lines` lines of a command's output, for error logs.
pub fn tail_lines(bytes: &[u8], max_lines: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_controls_keeps_hangul_and_escapes_newlines() {
        assert_eq!(escape_controls("가나\n다\t"), "가나\\n다\\t");
    }

    #[test]
    fn excerpt_marks_missing_newline_and_cuts_on_char_boundaries() {
        assert_eq!(excerpt(b"abc\n", 10), "\"abc\"");
        assert_eq!(excerpt(b"abc", 10), "\"abc\" (줄바꿈 없음)");
        assert_eq!(excerpt("가나다라\n".as_bytes(), 2), "\"가나...\"");
        assert_eq!(excerpt(b"a\rb\n", 10), "\"a\\rb\"");
    }

    #[test]
    fn millis_rounds_to_microseconds() {
        assert_eq!(millis(Duration::from_nanos(1_234_567)), 1.235);
        assert_eq!(format_millis(Duration::from_micros(12_340)), "12.3ms");
    }

    #[test]
    fn tail_lines_keeps_the_last_lines() {
        assert_eq!(tail_lines(b"a\nb\nc\n", 2), "b\nc");
        assert_eq!(tail_lines(b"", 2), "");
    }
}
