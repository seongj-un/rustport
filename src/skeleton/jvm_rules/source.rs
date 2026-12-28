//! The words of a piece of Java source, for the few things the rules read
//! there because the intermediate representation does not have them.

/// What a [`Token`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    Number,
    /// A string or a text block, with its quotes.
    Text,
    /// A character, with its quotes.
    Char,
    /// `->`, `::`, or one character of anything else.
    Mark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Token<'s> {
    pub kind: Kind,
    pub text: &'s str,
    pub line: u32,
}

impl Token<'_> {
    pub fn is(&self, text: &str) -> bool {
        self.text == text
    }
}

/// The words of `source`, whose first line is line `first`. Comments are
/// left out. Unicode escapes are read as they are written: the frontend
/// stops at those that Java would take for something else
/// (`frontends/java/Escapes.java`).
pub(super) fn tokens(source: &str, first: u32) -> Vec<Token<'_>> {
    let mut found = Vec::new();
    let (mut at, mut line) = (0, first);
    while let Some(c) = source[at..].chars().next() {
        let rest = &source[at..];
        let (kind, len) = if c.is_whitespace() {
            (None, c.len_utf8())
        } else if rest.starts_with("//") {
            (None, rest.find(['\n', '\r']).unwrap_or(rest.len()))
        } else if let Some(comment) = rest.strip_prefix("/*") {
            (None, comment.find("*/").map_or(rest.len(), |end| end + 4))
        } else if rest.starts_with("\"\"\"") {
            (Some(Kind::Text), closed(rest, "\"\"\""))
        } else if c == '"' {
            (Some(Kind::Text), closed(rest, "\""))
        } else if c == '\'' {
            (Some(Kind::Char), closed(rest, "'"))
        } else if c.is_ascii_digit() {
            (Some(Kind::Number), number(rest))
        } else if in_a_word(c) {
            let end = rest.find(|c| !in_a_word(c)).unwrap_or(rest.len());
            (Some(Kind::Word), end)
        } else if rest.starts_with("->") || rest.starts_with("::") {
            (Some(Kind::Mark), 2)
        } else {
            (Some(Kind::Mark), c.len_utf8())
        };
        let text = &rest[..len];
        if let Some(kind) = kind {
            found.push(Token { kind, text, line });
        }
        at += len;
        let returns = text.matches('\r').count() - text.matches("\r\n").count();
        let halved = text.ends_with('\r') && source[at..].starts_with('\n');
        line += (text.matches('\n').count() + returns - usize::from(halved)) as u32;
    }
    found
}

/// Outside of literals and comments Java takes nothing beyond ASCII but
/// names.
fn in_a_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$' || !c.is_ascii()
}

/// The length of a literal up to its closing `quote`.
fn closed(text: &str, quote: &str) -> usize {
    let mut at = quote.len();
    while at < text.len() {
        if text[at..].starts_with(quote) {
            return at + quote.len();
        }
        let step = |from: usize| text[from..].chars().next().map_or(0, char::len_utf8);
        at += if text[at..].starts_with('\\') {
            1 + step(at + 1)
        } else {
            step(at)
        };
    }
    text.len()
}

/// The length of a number: `1_000L`, `0x1F`, `1.5e-3f`, `1.`.
fn number(text: &str) -> usize {
    let hex = text.starts_with("0x") || text.starts_with("0X");
    let mut before = '0';
    for (at, c) in text.char_indices() {
        let exponent = if hex { "pP" } else { "eE" };
        let signed = matches!(c, '+' | '-') && exponent.contains(before);
        if !(in_a_word(c) || c == '.' || signed) {
            return at;
        }
        before = c;
    }
    text.len()
}

/// The arguments of the first `(..)` in `tokens`, each as its words; `None`
/// when there is none or it does not end.
pub(super) fn arguments<'t, 's>(tokens: &'t [Token<'s>]) -> Option<Vec<&'t [Token<'s>]>> {
    let open = tokens.iter().position(|t| t.is("("))?;
    let (mut depth, mut from, mut found) = (0, open + 1, Vec::new());
    for (i, token) in tokens.iter().enumerate().skip(open + 1) {
        match token.text {
            "(" | "[" | "{" => depth += 1,
            ")" if depth == 0 => {
                if from < i || !found.is_empty() {
                    found.push(&tokens[from..i]);
                }
                return Some(found);
            }
            ")" | "]" | "}" => depth -= 1,
            "," if depth == 0 => {
                found.push(&tokens[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    None
}

/// The value of a string literal with its quotes. `None` for what is not
/// one, for a text block and for a `\u` escape of half a character.
pub(super) fn text_of(literal: &str) -> Option<String> {
    let inner = literal.strip_prefix('"')?.strip_suffix('"')?;
    if literal.starts_with("\"\"\"") {
        return None;
    }
    let mut text = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        text.push(match chars.next()? {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'b' => '\u{8}',
            'f' => '\u{c}',
            's' => ' ',
            same @ ('"' | '\'' | '\\') => same,
            'u' => {
                while chars.next_if_eq(&'u').is_some() {}
                let digits: String = chars.by_ref().take(4).collect();
                char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
            }
            digit @ '0'..='7' => {
                let mut value = digit.to_digit(8)?;
                for _ in 0..if digit <= '3' { 2 } else { 1 } {
                    let Some(next) = chars.peek().and_then(|c| c.to_digit(8)) else {
                        break;
                    };
                    value = value * 8 + next;
                    chars.next();
                }
                char::from_u32(value)?
            }
            _ => return None,
        });
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(source: &str) -> Vec<&str> {
        tokens(source, 1).iter().map(|t| t.text).collect()
    }

    #[test]
    fn a_source_is_split_into_words() {
        assert_eq!(
            words("a.b(1_000L, x->y); // no\n/* no */ 이름::new"),
            [
                "a", ".", "b", "(", "1_000L", ",", "x", "->", "y", ")", ";", "이름", "::", "new"
            ]
        );
        assert_eq!(
            words("1.5e-3f-2 0x1F+1 a-1"),
            ["1.5e-3f", "-", "2", "0x1F", "+", "1", "a", "-", "1"]
        );
        // What is in a literal is no word, and an escaped quote ends none.
        assert_eq!(
            words(r#"f("a\"b // c", '\'', '"')"#),
            ["f", "(", r#""a\"b // c""#, ",", r"'\''", ",", "'\"'", ")"]
        );
        assert_eq!(
            words("x = \"\"\"\n  \"a\" b\n  \"\"\" + y"),
            ["x", "=", "\"\"\"\n  \"a\" b\n  \"\"\"", "+", "y"]
        );
        assert_eq!(words("\"open"), ["\"open"]);
        // A line of Java also ends with a carriage return.
        assert_eq!(words("a // no\r+ b // no\r\nc"), ["a", "+", "b", "c"]);
        // Whatever is beyond ASCII is of a name: Java takes nothing else.
        assert_eq!(
            words("cafe\u{301} + \u{20ac}1"),
            ["cafe\u{301}", "+", "\u{20ac}1"]
        );
        assert_eq!(words("/* open"), [""; 0]);
    }

    #[test]
    fn a_word_knows_its_line() {
        let source = "a /* 1\n2 */ b\n\"\"\"\nx\"\"\" c // d\ne";
        let lines: Vec<(&str, u32)> = tokens(source, 10)
            .iter()
            .filter(|t| t.kind == Kind::Word)
            .map(|t| (t.text, t.line))
            .collect();
        assert_eq!(lines, [("a", 10), ("b", 11), ("c", 13), ("e", 14)]);
        let lines: Vec<u32> = tokens("a\rb\r\nc\n\rd", 1).iter().map(|t| t.line).collect();
        assert_eq!(lines, [1, 2, 3, 5]);
    }

    #[test]
    fn arguments_are_split_at_their_own_commas() {
        let show = |source: &str| {
            arguments(&tokens(source, 1)).map(|all| {
                all.iter()
                    .map(|one| one.iter().map(|t| t.text).collect::<String>())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            show("ON(1, f(2, 3), \",\")").unwrap(),
            ["1", "f(2,3)", "\",\""]
        );
        assert_eq!(show("ON()").unwrap(), [""; 0]);
        assert_eq!(show("ON"), None);
        assert_eq!(show("ON(1"), None);
    }

    #[test]
    fn a_string_literal_has_its_value() {
        assert_eq!(text_of(r#""a\tb\\s+\"""#).unwrap(), "a\tb\\s+\"");
        assert_eq!(
            text_of(r#""\u00e9\uu0041\0\101\18""#).unwrap(),
            "\u{e9}A\0A\u{1}8"
        );
        // An octal escape has three digits at most.
        assert_eq!(
            text_of(r#""\0331\0001\477\400""#).unwrap(),
            "\u{1b}1\u{0}1'7 0"
        );
        assert_eq!(text_of(r#""\ud800""#), None);
        assert_eq!(text_of("\"\"\"\nx\"\"\""), None);
        assert_eq!(text_of("x"), None);
        assert_eq!(text_of("\"\"").unwrap(), "");
    }
}
