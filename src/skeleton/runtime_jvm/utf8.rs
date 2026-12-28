//! UTF-8 from and to the units of a string, with what the JDK puts in the
//! place of what is not UTF-8.

use super::character;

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

/// Adds the units of `bytes` to `to` until that has `most`, and gives how
/// many bytes that took. A character whose rest is not there yet stays,
/// unless these are the `last` bytes.
pub(super) fn decode(bytes: &[u8], last: bool, to: &mut Vec<u16>, most: usize) -> usize {
    let mut at = 0;
    while at < bytes.len() && to.len() < most {
        if bytes[at] < 0x80 {
            to.push(bytes[at].into());
            at += 1;
            continue;
        }
        let (c, n) = match start(&bytes[at..]) {
            Start::Char(c) => (c, c.len_utf8()),
            Start::Bad(n) => (char::REPLACEMENT_CHARACTER, n),
            Start::Part if last => (char::REPLACEMENT_CHARACTER, bytes.len() - at),
            Start::Part => break,
        };
        if to.len() + c.len_utf16() > most {
            break;
        }
        to.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        at += n;
    }
    at
}

/// Adds the UTF-8 of `units` to `to`: an unpaired surrogate is `?`. The
/// first half of a pair at the end waits in `half` for what comes next.
pub(super) fn encode(units: &[u16], half: &mut Option<u16>, to: &mut Vec<u8>) {
    for &unit in units {
        if let Some(high) = half.take() {
            if character::is_low_surrogate(unit) {
                let code = character::to_code_point(high, unit) as u32;
                push(char::from_u32(code), to);
                continue;
            }
            to.push(b'?');
        }
        if character::is_high_surrogate(unit) {
            *half = Some(unit);
        } else {
            push(char::from_u32(unit.into()), to);
        }
    }
}

fn push(c: Option<char>, to: &mut Vec<u8>) {
    let c = c.unwrap_or('?');
    to.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
}
