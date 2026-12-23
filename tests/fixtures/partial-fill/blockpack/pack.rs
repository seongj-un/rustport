// The bodies of blockpack's core for the selection `pack_block`,
// `rle_encode`, `unpack_block` (the bundle adds `adler32`, `get_le32`,
// `put_le32`, `rle_decode`), written by hand from
// `samples/c/blockpack/src/pack.c` and `pack.h` alone: what a model's
// answer to the fill request holds. `tests/partial_fill.rs` sends it as
// that answer; it is no recording of a model.

const ADLER_MOD: u32 = 65521;
const PACK_HEADER: usize = 12;
const PACK_FAILED: usize = usize::MAX;

pub fn G_TOTAL_RAW() -> usize {
    0
}

pub fn G_TOTAL_PACKED() -> usize {
    0
}

pub fn adler32(mut buf: &[u8], mut len: usize) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for byte in &buf[..len] {
        a = (a + *byte as u32) % ADLER_MOD;
        b = (b + a) % ADLER_MOD;
    }
    (b << 16) | a
}

/// Where the run that starts at `p` ends: at most 255 equal bytes.
fn run_end(src: &[u8], src_len: usize, p: usize) -> usize {
    let b = src[p];
    let mut q = p + 1;
    while q < src_len && src[q] == b && q - p < 255 {
        q += 1;
    }
    q
}

pub fn rle_encode(
    mut src: &[u8],
    mut src_len: usize,
    mut dst: &mut [std::mem::MaybeUninit<u8>],
    mut dst_size: usize,
) -> usize {
    let mut p = 0usize;
    let mut o = 0usize;
    while p < src_len {
        let q = run_end(src, src_len, p);
        if dst_size - o < 2 {
            return PACK_FAILED;
        }
        dst[o].write((q - p) as u8);
        dst[o + 1].write(src[p]);
        o += 2;
        p = q;
    }
    o
}

/// What `rle_decode` does, with how far it got: the bytes it wrote into
/// `dst`, and whether every pair fit.
fn decode_runs(src: &[u8], src_len: usize, dst: &mut [u8], dst_size: usize) -> (usize, bool) {
    if src_len % 2 != 0 {
        return (0, false);
    }
    let mut p = 0usize;
    let mut o = 0usize;
    let mut room = dst_size;
    while p < src_len {
        let count = src[p] as usize;
        if count == 0 || count > room {
            return (o, false);
        }
        dst[o..o + count].fill(src[p + 1]);
        o += count;
        room -= count;
        p += 2;
    }
    (o, true)
}

pub fn rle_decode(
    mut src: &[u8],
    mut src_len: usize,
    mut dst: &mut [u8],
    mut dst_size: usize,
) -> usize {
    match decode_runs(src, src_len, dst, dst_size) {
        (written, true) => written,
        (_, false) => PACK_FAILED,
    }
}

fn put_le32(mut at: &mut [u8], mut at_size: usize, mut v: u32) {
    let mut i = 0usize;
    while i < 4 && i < at_size {
        at[i] = (v >> (8 * i)) as u8;
        i += 1;
    }
}

fn get_le32(mut at: &[u8], mut at_size: usize) -> u32 {
    let mut v: u32 = 0;
    let mut i = 0usize;
    while i < 4 && i < at_size {
        v |= (at[i] as u32) << (8 * i);
        i += 1;
    }
    v
}

pub fn pack_block(
    mut src: &[u8],
    mut src_len: usize,
    mut dst: &mut [std::mem::MaybeUninit<u8>],
    mut dst_size: usize,
) -> usize {
    if dst_size < PACK_HEADER || src_len > 0xffff_ffff {
        return PACK_FAILED;
    }
    // The pairs in a buffer of this function's own, as the C code keeps
    // them in `body`: with two bytes of room for every source byte the
    // encoding cannot fail.
    let mut body: Vec<u8> = Vec::with_capacity(2 * src_len.min(1 << 16));
    let mut p = 0usize;
    while p < src_len {
        let q = run_end(src, src_len, p);
        body.push((q - p) as u8);
        body.push(src[p]);
        p = q;
    }
    let used = body.len();
    if used > dst_size - PACK_HEADER {
        return PACK_FAILED;
    }
    let mut header = [0u8; PACK_HEADER];
    header[..4].copy_from_slice(b"BPK1");
    put_le32(&mut header[4..8], 4, src_len as u32);
    put_le32(&mut header[8..12], 4, adler32(src, src_len));
    for (slot, byte) in dst.iter_mut().zip(header.iter().chain(body.iter())) {
        slot.write(*byte);
    }
    PACK_HEADER + used
}

pub fn unpack_block(
    mut src: &[u8],
    mut src_len: usize,
    mut dst: &mut [std::mem::MaybeUninit<u8>],
    mut dst_size: usize,
) -> usize {
    if src_len < PACK_HEADER || &src[..4] != b"BPK1" {
        return PACK_FAILED;
    }
    let want = get_le32(&src[4..8], 4) as usize;
    if want > dst_size {
        return PACK_FAILED;
    }
    // The C code decodes straight into `dst` and reads it back for the
    // checksum. The output buffer here can only be written, so the runs
    // go into a buffer of this function's own, and what the C code wrote
    // into `dst` (also when it gives up part of the way) is written out.
    let mut own = vec![0u8; want];
    let (written, whole) = decode_runs(&src[PACK_HEADER..], src_len - PACK_HEADER, &mut own, want);
    for (slot, byte) in dst.iter_mut().zip(&own[..written]) {
        slot.write(*byte);
    }
    let got = if whole { written } else { PACK_FAILED };
    if got != want || adler32(&own, got) != get_le32(&src[8..12], 4) {
        return PACK_FAILED;
    }
    got
}
