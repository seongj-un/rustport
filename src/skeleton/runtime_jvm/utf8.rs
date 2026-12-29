//! UTF-8 from and to the units of a string, with what the JDK puts in the
//! place of what is not UTF-8, or with its exception.

use super::{Throwable, character};

/// The start of some bytes.
enum Start {
    Char(char),
    /// So many bytes that are not UTF-8, for one U+FFFD.
    Bad(usize),
    /// A character that needs more bytes than there are.
    Part,
}

fn start(bytes: &[u8]) -> Start {
    if let [0xED, 0xA0..=0xBF, rest @ ..] = bytes {
        // A surrogate, which counts as one.
        return match rest {
            [] => Start::Part,
            [0x80..=0xBF, ..] => Start::Bad(3),
            _ => Start::Bad(2),
        };
    }
    let first = &bytes[..bytes.len().min(4)];
    let (valid, error) = match std::str::from_utf8(first) {
        Ok(text) => (text, None),
        Err(e) => {
            let valid = std::str::from_utf8(&first[..e.valid_up_to()]).unwrap_or_default();
            (valid, e.error_len())
        }
    };
    match (valid.chars().next(), error) {
        (Some(c), _) => Start::Char(c),
        (None, Some(n)) => Start::Bad(n),
        (None, None) => Start::Part,
    }
}

/// How far [`decode`] got.
pub(super) struct Decoded {
    /// How many bytes it took.
    pub bytes: usize,
    /// How many bytes come next that are not UTF-8, when it is strict.
    pub bad: Option<usize>,
}

/// How many units there must be room for before the JDK looks at the last of
/// the `n` bytes that begin with `first` and are not UTF-8.
fn room(first: u8, n: usize) -> usize {
    match (first, n) {
        (0xC2..=0xDF, _) | (0xE0..=0xEF, 2..) => 1,
        (0xF0..=0xF4, 3) => 2,
        _ => 0,
    }
}

/// Adds the units of `bytes` to `to` until that has `most`. A character
/// whose rest is not there yet stays, unless these are the `last` bytes.
/// What is not UTF-8 is U+FFFD; a `strict` one ends there.
pub(super) fn decode(
    bytes: &[u8],
    last: bool,
    strict: bool,
    to: &mut Vec<u16>,
    most: usize,
) -> Decoded {
    let mut at = 0;
    let mut bad = None;
    while at < bytes.len() {
        let left = most - to.len();
        if bytes[at] < 0x80 {
            if left == 0 {
                break;
            }
            to.push(bytes[at].into());
            at += 1;
            continue;
        }
        let (c, n, room) = match start(&bytes[at..]) {
            Start::Char(c) => (Some(c), c.len_utf8(), c.len_utf16()),
            Start::Bad(n) => (None, n, room(bytes[at], n)),
            Start::Part if last => (None, bytes.len() - at, 0),
            Start::Part => break,
        };
        if room > left {
            break;
        }
        if c.is_none() && strict {
            bad = Some(n);
            break;
        }
        if left == 0 {
            break;
        }
        let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
        to.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        at += n;
    }
    Decoded { bytes: at, bad }
}

/// All of `bytes` as units, with U+FFFD for what is not UTF-8.
pub(super) fn decode_all(bytes: &[u8]) -> Vec<u16> {
    let mut units = Vec::new();
    decode(bytes, true, false, &mut units, usize::MAX);
    units
}

/// Adds the UTF-8 of `units` to `to`: an unpaired surrogate is `?`. The
/// first half of a pair at the end waits in `half` for what comes next.
pub(super) fn encode(units: &[u16], half: &mut Option<u16>, to: &mut Vec<u8>) {
    _ = encode_to(units, half, false, |c| {
        to.extend_from_slice(c);
        Ok(())
    });
}

/// As [`encode`], character by character. A `strict` one has an exception
/// for an unpaired surrogate; one that waited before still does after it.
pub(super) fn encode_to(
    units: &[u16],
    half: &mut Option<u16>,
    strict: bool,
    mut to: impl FnMut(&[u8]) -> Result<(), Throwable>,
) -> Result<(), Throwable> {
    let waited = *half;
    for (i, &unit) in units.iter().enumerate() {
        let mut c = char::from_u32(unit.into());
        if let Some(high) = half.take() {
            if character::is_low_surrogate(unit) {
                c = char::from_u32(character::to_code_point(high, unit) as u32);
            } else if strict {
                *half = waited.filter(|_| i == 0);
                return Err(malformed(1));
            } else {
                to(b"?")?;
            }
        }
        if character::is_high_surrogate(unit) {
            *half = Some(unit);
        } else if c.is_none() && strict {
            return Err(malformed(1));
        } else {
            to(c.unwrap_or('?').encode_utf8(&mut [0; 4]).as_bytes())?;
        }
    }
    Ok(())
}

fn wrong(kind: &str, length: usize) -> Throwable {
    let class = ["java.nio.charset.", kind, "Exception"].concat();
    Throwable::new(&class, format!("Input length = {length}"))
}

/// `MalformedInputException` for `length` bytes or units.
pub(super) fn malformed(length: usize) -> Throwable {
    wrong("MalformedInput", length)
}

/// The text of a whole file, as `Files.readString` reads it.
pub(super) fn text(bytes: Vec<u8>) -> Result<String, Throwable> {
    String::from_utf8(bytes).map_err(|e| {
        let bad = &e.as_bytes()[e.utf8_error().valid_up_to()..];
        // It counts another way than the readers do.
        let goes_on = |i: usize| matches!(bad[i], 0x80..=0xBF);
        malformed(match (bad[0], bad.len()) {
            (0xE0..=0xEF, 3..) => 3,
            (0xE0, 2) if bad[1] < 0xA0 || !goes_on(1) => 2,
            (0xE1..=0xEF, 2) if !goes_on(1) => 2,
            (0xF0..=0xF7, 4..) => 4,
            _ => 1,
        })
    })
}

/// The bytes of the text for a whole file, as `Files.writeString` makes
/// them.
pub(super) fn bytes(units: &[u16]) -> Result<Vec<u8>, Throwable> {
    let text = String::from_utf16(units).map_err(|_| wrong("UnmappableCharacter", 1))?;
    Ok(text.into_bytes())
}
