//! Text helpers for one-line messages and report excerpts.

use std::path::Path;
use std::time::Duration;

/// Whether `c` ends a line somewhere or changes what a reader sees of the
/// line around it: a control character (newline, carriage return, escape,
/// U+0085 ...), the line and paragraph separators, the characters that turn
/// the direction of the text after them, and the invisible marks that have
/// a direction and so move the punctuation next to them.
fn breaks_a_line(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}'
        )
}

/// Replaces the characters that would break or reorder a line (newline,
/// tab, escape, U+2028, U+202E ...) with visible escapes, so a value from
/// outside cannot break a one-line message or end a `//` comment of the
/// generated Rust. Any other text comes back as it was, a `\` too: a text
/// may be escaped twice on its way, and names and notes with a `\` stay as
/// recorded prompts have them.
pub fn escape_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if breaks_a_line(c) {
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

/// One line of program output for a report: invalid UTF-8 replaced, what
/// would break or turn the line escaped as in [`escape_controls`], at most
/// `max` characters. A `\` is doubled and a line without its final `\n` is
/// marked, so two lines that differ only there do not look the same.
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
        if c == '\\' || breaks_a_line(c) {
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

/// The path `bytes` as in a file URL: every byte but ASCII letters, digits
/// and `/-._~` as `%EA`.
pub fn percent_encoded(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for byte in bytes {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(byte) {
            out.push(char::from(*byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `text` up to `most` bytes, then `...`.
pub fn cut(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_string();
    }
    let mut to = most;
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    format!("{}...", &text[..to])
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

    /// Issue #146: a line of program output that turns the text after it,
    /// or breaks its line with U+2028, showed as something else in the
    /// comparison.
    #[test]
    fn an_excerpt_shows_what_breaks_or_turns_its_line() {
        let line = "합 \u{202e}21\u{2028}가\u{1b}[2K\n";
        assert_eq!(
            excerpt(line.as_bytes(), 40),
            "\"합 \\u{202e}21\\u{2028}가\\u{1b}[2K\""
        );
        // Counted by the characters of the line, not of the escapes.
        assert_eq!(excerpt("a\u{202e}bc\n".as_bytes(), 2), "\"a\\u{202e}...\"");
    }

    /// Issue #206: a tab and the two characters `\t` were shown the same,
    /// so a line that differs from another in them looked equal to it.
    #[test]
    fn an_excerpt_tells_a_backslash_from_an_escape() {
        for (line, shown) in [
            ("a\tb\n", r#""a\tb""#),
            ("a\\tb\n", r#""a\\tb""#),
            ("\u{202e}\n", r#""\u{202e}""#),
            ("\\u{202e}\n", r#""\\u{202e}""#),
            ("C:\\", r#""C:\\" (줄바꿈 없음)"#),
        ] {
            assert_eq!(excerpt(line.as_bytes(), 40), shown, "{line:?}");
        }
        assert_eq!(excerpt(b"\\\\\\\n", 2), r#""\\\\...""#);
    }

    #[test]
    fn escape_controls_keeps_hangul_and_escapes_newlines() {
        assert_eq!(escape_controls("가나\n다\t"), "가나\\n다\\t");
    }

    /// Issue #136: each character that breaks or turns a line, at both
    /// ends of its range, and the ones next to them, which stay.
    #[test]
    fn escape_controls_escapes_what_breaks_or_turns_a_line_and_nothing_else() {
        for (c, shown) in [
            ('\0', "\\u{0}"),
            ('\t', "\\t"),
            ('\n', "\\n"),
            ('\r', "\\r"),
            ('\u{1b}', "\\u{1b}"),
            ('\u{1f}', "\\u{1f}"),
            ('\u{7f}', "\\u{7f}"),
            ('\u{80}', "\\u{80}"),
            ('\u{85}', "\\u{85}"),
            ('\u{9f}', "\\u{9f}"),
            ('\u{61c}', "\\u{61c}"),
            ('\u{200e}', "\\u{200e}"),
            ('\u{200f}', "\\u{200f}"),
            ('\u{2028}', "\\u{2028}"),
            ('\u{2029}', "\\u{2029}"),
            ('\u{202a}', "\\u{202a}"),
            ('\u{202e}', "\\u{202e}"),
            ('\u{2066}', "\\u{2066}"),
            ('\u{2069}', "\\u{2069}"),
        ] {
            assert_eq!(escape_controls(&format!("a{c}b")), format!("a{shown}b"));
        }
        for kept in [
            "kind",
            "a b~",
            "a\u{a0}b",
            "a\u{61b}b",
            "a\u{61d}b",
            "a\u{200d}b",
            "a\u{2010}b",
            "a\u{2027}b",
            "a\u{202f}b",
            "a\u{2065}b",
            "a\u{206a}b",
            "종류",
            "it's \"q\" \\n `x`",
        ] {
            assert_eq!(escape_controls(kept), kept);
        }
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
