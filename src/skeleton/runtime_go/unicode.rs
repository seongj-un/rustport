//! Go's `unicode`: rune classes and case mapping by Go's own tables
//! (`tables.rs`, Unicode 17.0.0 for Go 1.27). A rune is an `i32`; a
//! negative one or one past `0x10FFFF` is in no class.

use super::tables;

/// `unicode.MaxRune`.
pub const MAX_RUNE: i32 = 0x10FFFF;
/// `unicode.ReplacementChar`.
pub const REPLACEMENT_CHAR: i32 = 0xFFFD;

fn in_table(table: &[(u32, u32, u32)], r: i32) -> bool {
    if r < 0 {
        return false;
    }
    let r = r as u32;
    // The last range whose start is at or before r.
    let i = table.partition_point(|&(lo, _, _)| lo <= r);
    if i == 0 {
        return false;
    }
    let (lo, hi, stride) = table[i - 1];
    r <= hi && (r - lo).is_multiple_of(stride)
}

fn map_rune(table: &[(u32, u32, u32, i32)], r: i32) -> i32 {
    if r < 0 {
        return r;
    }
    let u = r as u32;
    let i = table.partition_point(|&(lo, _, _, _)| lo <= u);
    if i == 0 {
        return r;
    }
    let (lo, hi, stride, delta) = table[i - 1];
    if u <= hi && (u - lo).is_multiple_of(stride) {
        r + delta
    } else {
        r
    }
}

/// `unicode.IsPrint`: letters, marks, numbers, punctuation, symbols and
/// the ASCII space.
pub fn is_print(r: i32) -> bool {
    in_table(tables::PRINT, r)
}

/// `unicode.IsGraphic` is outside stage 4; `IsLetter`: category L.
pub fn is_letter(r: i32) -> bool {
    if (0..0x80).contains(&r) {
        return (r as u8).is_ascii_alphabetic();
    }
    in_table(tables::LETTER, r)
}

/// `unicode.IsDigit`: category Nd.
pub fn is_digit(r: i32) -> bool {
    if (0..0x80).contains(&r) {
        return (r as u8).is_ascii_digit();
    }
    in_table(tables::DIGIT, r)
}

/// `unicode.IsNumber`: category N.
pub fn is_number(r: i32) -> bool {
    in_table(tables::NUMBER, r)
}

/// `unicode.IsPunct`: category P.
pub fn is_punct(r: i32) -> bool {
    in_table(tables::PUNCT, r)
}

/// `unicode.IsUpper`: category Lu.
pub fn is_upper(r: i32) -> bool {
    in_table(tables::UPPER, r)
}

/// `unicode.IsLower`: category Ll.
pub fn is_lower(r: i32) -> bool {
    in_table(tables::LOWER, r)
}

/// `unicode.IsSpace`: `\t \n \v \f \r`, space, U+0085, U+00A0 and the
/// White_Space runes beyond Latin-1.
pub fn is_space(r: i32) -> bool {
    if (0..=0xFF).contains(&r) {
        return matches!(r, 0x09..=0x0D | 0x20 | 0x85 | 0xA0);
    }
    char::from_u32(r as u32).is_some_and(char::is_whitespace)
}

/// `unicode.ToUpper`.
pub fn to_upper(r: i32) -> i32 {
    if (0..0x80).contains(&r) {
        return (r as u8).to_ascii_uppercase() as i32;
    }
    map_rune(tables::TO_UPPER, r)
}

/// `unicode.ToLower`.
pub fn to_lower(r: i32) -> i32 {
    if (0..0x80).contains(&r) {
        return (r as u8).to_ascii_lowercase() as i32;
    }
    map_rune(tables::TO_LOWER, r)
}

/// A rune as a `char`: U+FFFD for a surrogate or a value past `MaxRune`.
pub fn to_char(r: i32) -> char {
    if r < 0 {
        return '\u{FFFD}';
    }
    char::from_u32(r as u32).unwrap_or('\u{FFFD}')
}
