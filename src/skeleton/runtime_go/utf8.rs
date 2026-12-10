//! Go's `unicode/utf8`. Go strings may hold any bytes; a Rust `String`
//! holds valid UTF-8 only, so invalid input is outside stage 4 (decision
//! 4). The byte functions take `&[u8]` and decode as Go does: an invalid
//! byte is `RuneError` of width 1.

/// `utf8.RuneError`.
pub const RUNE_ERROR: i32 = 0xFFFD;
/// `utf8.RuneSelf`.
pub const RUNE_SELF: i32 = 0x80;
/// `utf8.UTFMax`.
pub const UTF_MAX: usize = 4;
/// `utf8.MaxRune`.
pub const MAX_RUNE: i32 = 0x10FFFF;

/// `utf8.DecodeRune(p)`: the first rune and its width; `(RuneError, 1)`
/// for an invalid sequence, `(RuneError, 0)` for an empty one.
pub fn decode_rune(p: &[u8]) -> (i32, usize) {
    if p.is_empty() {
        return (RUNE_ERROR, 0);
    }
    let b0 = p[0];
    if b0 < 0x80 {
        return (b0 as i32, 1);
    }
    let width = match b0 {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return (RUNE_ERROR, 1),
    };
    if p.len() < width {
        return (RUNE_ERROR, 1);
    }
    match std::str::from_utf8(&p[..width]) {
        Ok(s) => (s.chars().next().map_or(RUNE_ERROR, |c| c as i32), width),
        Err(_) => (RUNE_ERROR, 1),
    }
}

/// `utf8.DecodeRuneInString(s)`.
pub fn decode_rune_in_string(s: &str) -> (i32, usize) {
    decode_rune(s.as_bytes())
}

/// `utf8.DecodeLastRune(p)`.
pub fn decode_last_rune(p: &[u8]) -> (i32, usize) {
    if p.is_empty() {
        return (RUNE_ERROR, 0);
    }
    let end = p.len();
    let lim = end.saturating_sub(UTF_MAX);
    let mut start = end - 1;
    if p[start] < 0x80 {
        return (p[start] as i32, 1);
    }
    while start > lim && (p[start] & 0xC0) == 0x80 {
        start -= 1;
    }
    let (r, size) = decode_rune(&p[start..end]);
    if start + size != end {
        return (RUNE_ERROR, 1);
    }
    (r, size)
}

/// `utf8.DecodeLastRuneInString(s)`.
pub fn decode_last_rune_in_string(s: &str) -> (i32, usize) {
    decode_last_rune(s.as_bytes())
}

/// `utf8.RuneLen(r)`: bytes to encode `r`, -1 when it is not a valid
/// rune.
pub fn rune_len(r: i32) -> i64 {
    match r {
        r if r < 0 => -1,
        0..=0x7F => 1,
        0x80..=0x7FF => 2,
        0xD800..=0xDFFF => -1,
        0x800..=0xFFFF => 3,
        0x10000..=MAX_RUNE => 4,
        _ => -1,
    }
}

/// `utf8.EncodeRune(p, r)`: writes `r` (RuneError when invalid) at the
/// start of `p` and gives the bytes written.
pub fn encode_rune(p: &mut [u8], r: i32) -> usize {
    let c = super::unicode::to_char(r);
    c.encode_utf8(p).len()
}

/// `utf8.AppendRune(p, r)`.
pub fn append_rune(p: &mut Vec<u8>, r: i32) {
    let mut buf = [0u8; 4];
    let n = encode_rune(&mut buf, r);
    p.extend_from_slice(&buf[..n]);
}

/// `utf8.RuneCount(p)`: invalid bytes count one each.
pub fn rune_count(p: &[u8]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < p.len() {
        let (_, w) = decode_rune(&p[i..]);
        i += w.max(1);
        n += 1;
    }
    n
}

/// `utf8.RuneCountInString(s)`.
pub fn rune_count_in_string(s: &str) -> usize {
    s.chars().count()
}

/// `utf8.ValidString(s)`: always true for a Rust string.
pub fn valid_string(s: &str) -> bool {
    std::str::from_utf8(s.as_bytes()).is_ok()
}

/// `utf8.Valid(p)`.
pub fn valid(p: &[u8]) -> bool {
    std::str::from_utf8(p).is_ok()
}

/// `utf8.ValidRune(r)`.
pub fn valid_rune(r: i32) -> bool {
    (0..0xD800).contains(&r) || (0xE000..=MAX_RUNE).contains(&r)
}

/// `utf8.FullRune(p)`: whether `p` starts with a whole rune (or an invalid
/// byte, which counts as one).
pub fn full_rune(p: &[u8]) -> bool {
    if p.is_empty() {
        return false;
    }
    let need = match p[0] {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        // ASCII or an invalid first byte.
        _ => return true,
    };
    if p.len() >= need {
        return true;
    }
    // Short or invalid: the second byte's range depends on the first.
    let (lo, hi) = match p[0] {
        0xE0 => (0xA0, 0xBF),
        0xED => (0x80, 0x9F),
        0xF0 => (0x90, 0xBF),
        0xF4 => (0x80, 0x8F),
        _ => (0x80, 0xBF),
    };
    if p.len() > 1 && !(lo..=hi).contains(&p[1]) {
        return true;
    }
    p.len() > 2 && !(0x80..=0xBF).contains(&p[2])
}
