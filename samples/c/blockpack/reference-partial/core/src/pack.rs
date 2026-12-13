//! The reference core of blockpack's partial conversion: `pack.c`'s
//! computing functions written by hand in safe Rust, with the signatures
//! the rules gave them (docs/partial.md "C"). Each one does what the C
//! function does, byte for byte, failures included (`PACK_FAILED`).
//!
//! What a chosen function writes through a pointer is `MaybeUninit` (the
//! program's `malloc`ed memory): written with `write`, never read. A
//! function that reads back what it wrote keeps its own copy.

use std::mem::MaybeUninit;

/// C `struct block_stats_struct`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BlockStatsStruct {
    pub longest_run: u32,
    pub distinct: u32,
    pub zeros: u32,
    pub checksum: u32,
}

/// `PACK_HEADER`: "BPK1", the unpacked length, the Adler-32.
const PACK_HEADER: usize = 12;
/// `PACK_FAILED`: `(size_t)-1`.
const PACK_FAILED: usize = usize::MAX;
const ADLER_MOD: u32 = 65521;

pub fn adler32(buf: &[u8], len: usize) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in &buf[..len] {
        a = (a + u32::from(byte)) % ADLER_MOD;
        b = (b + a) % ADLER_MOD;
    }
    (b << 16) | a
}

/// (count, byte) pairs, runs of at most 255.
pub fn rle_encode(src: &[u8], src_len: usize, dst: &mut [u8], dst_size: usize) -> usize {
    let mut p = 0;
    let mut o = 0;
    while p < src_len {
        let b = src[p];
        let mut q = p + 1;
        while q < src_len && src[q] == b && q - p < 255 {
            q += 1;
        }
        if dst_size - o < 2 {
            return PACK_FAILED;
        }
        dst[o] = (q - p) as u8;
        dst[o + 1] = b;
        o += 2;
        p = q;
    }
    o
}

pub fn rle_decode(src: &[u8], src_len: usize, dst: &mut [u8], dst_size: usize) -> usize {
    let mut plain = Vec::new();
    let got = decode_runs(src, src_len, &mut plain, dst_size);
    dst[..plain.len()].copy_from_slice(&plain);
    got
}

/// `rle_decode` appending to `plain`: on failure `plain` holds the runs C
/// wrote before it stopped.
fn decode_runs(src: &[u8], src_len: usize, plain: &mut Vec<u8>, dst_size: usize) -> usize {
    if src_len % 2 != 0 {
        return PACK_FAILED;
    }
    let mut p = 0;
    let mut room = dst_size;
    while p < src_len {
        let count = usize::from(src[p]);
        if count == 0 || count > room {
            return PACK_FAILED;
        }
        plain.resize(plain.len() + count, src[p + 1]);
        room -= count;
        p += 2;
    }
    plain.len()
}

/// Writes `from` to the start of `to`.
fn write_all(to: &mut [MaybeUninit<u8>], from: &[u8]) {
    for (slot, &b) in to.iter_mut().zip(from) {
        slot.write(b);
    }
}

fn put_le32(at: &mut [u8], at_size: usize, v: u32) {
    for i in 0..4.min(at_size) {
        at[i] = (v >> (8 * i)) as u8;
    }
}

fn get_le32(at: &[u8], at_size: usize) -> u32 {
    let mut v = 0;
    for i in 0..4.min(at_size) {
        v |= u32::from(at[i]) << (8 * i);
    }
    v
}

pub fn pack_block(
    src: &[u8],
    src_len: usize,
    dst: &mut [MaybeUninit<u8>],
    dst_size: usize,
) -> usize {
    if dst_size < PACK_HEADER || src_len > 0xffff_ffff {
        return PACK_FAILED;
    }
    // The run pairs go to a buffer of their own first: on failure `dst`
    // is left as it was, as in C.
    let room = 2 * src_len;
    let mut body = vec![0u8; room + 1];
    let used = rle_encode(src, src_len, &mut body, room);
    if used == PACK_FAILED || used > dst_size - PACK_HEADER {
        return PACK_FAILED;
    }
    let mut header = [0u8; PACK_HEADER];
    header[..4].copy_from_slice(b"BPK1");
    put_le32(&mut header[4..], 4, src_len as u32);
    put_le32(&mut header[8..], 4, adler32(src, src_len));
    write_all(&mut dst[..PACK_HEADER], &header);
    write_all(&mut dst[PACK_HEADER..PACK_HEADER + used], &body[..used]);
    PACK_HEADER + used
}

pub fn unpack_block(
    src: &[u8],
    src_len: usize,
    dst: &mut [MaybeUninit<u8>],
    dst_size: usize,
) -> usize {
    if src_len < PACK_HEADER || &src[..4] != b"BPK1" {
        return PACK_FAILED;
    }
    let want = get_le32(&src[4..], 4) as usize;
    if want > dst_size {
        return PACK_FAILED;
    }
    // C decodes into `dst` and reads it back for the checksum: the bytes
    // go to a buffer of our own, and to `dst` as far as C wrote them
    // (failure or not).
    let mut plain = Vec::new();
    let got = decode_runs(&src[PACK_HEADER..], src_len - PACK_HEADER, &mut plain, want);
    write_all(dst, &plain);
    if got != want || adler32(&plain, got) != get_le32(&src[8..], 4) {
        return PACK_FAILED;
    }
    got
}

pub fn block_stats(buf: &[u8], len: usize) -> BlockStatsStruct {
    let mut s = BlockStatsStruct::default();
    let mut seen = [false; 256];
    let mut run: u32 = 0;
    for i in 0..len {
        let b = buf[i];
        if !seen[usize::from(b)] {
            seen[usize::from(b)] = true;
            s.distinct = s.distinct.wrapping_add(1);
        }
        if b == 0 {
            s.zeros = s.zeros.wrapping_add(1);
        }
        run = if i > 0 && buf[i - 1] == b {
            run.wrapping_add(1)
        } else {
            1
        };
        if run > s.longest_run {
            s.longest_run = run;
        }
    }
    s.checksum = adler32(buf, len);
    s
}

pub fn minmax(
    vals: &[i32],
    count: usize,
    lo: &mut MaybeUninit<i32>,
    hi: &mut MaybeUninit<i32>,
) {
    let mut a = 0;
    let mut b = 0;
    for (i, &v) in vals[..count].iter().enumerate() {
        if i == 0 || v < a {
            a = v;
        }
        if i == 0 || v > b {
            b = v;
        }
    }
    lo.write(a);
    hi.write(b);
}

/// `line` is the C string without its NUL.
pub fn count_fields(line: &[u8], delim: u8) -> i32 {
    let mut fields = 1i32;
    for &c in line {
        if c == b'\n' {
            break;
        }
        if c == delim {
            fields += 1;
        }
    }
    fields
}
