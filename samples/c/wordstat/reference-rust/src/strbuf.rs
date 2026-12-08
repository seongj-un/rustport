//! Growable byte buffer (strbuf.c). `Vec<u8>` already grows on its own and
//! aborts on allocation failure, so only the operations main uses remain.

use std::io::{self, Read};

#[derive(Default)]
pub struct StrBuf {
    data: Vec<u8>,
}

impl StrBuf {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn append(&mut self, s: &[u8]) {
        self.data.extend_from_slice(s);
    }

    /// Appends everything left in `r`. An error means a read error
    /// (sb_read_file returning -1).
    pub fn read_file(&mut self, r: &mut impl Read) -> io::Result<()> {
        r.read_to_end(&mut self.data).map(|_| ())
    }

    pub fn reset(&mut self) {
        self.data.clear();
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }
}
