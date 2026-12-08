//! Word counts (table.c). The C version is a chained hash table with FNV-1a
//! hashing; a `HashMap` gives the same counts. Its iteration order never
//! reaches the output because main sorts the list first.

use std::collections::HashMap;

/// One distinct word with its count (struct entry).
pub struct Entry<'a> {
    pub word: &'a [u8],
    pub count: i64,
}

pub struct Table {
    counts: HashMap<Vec<u8>, i64>,
}

impl Table {
    pub fn new(nbuckets: usize) -> Self {
        Table {
            counts: HashMap::with_capacity(nbuckets),
        }
    }

    /// Counts one more occurrence of `word`, adding it on first sight.
    pub fn add(&mut self, word: &[u8]) {
        match self.counts.get_mut(word) {
            Some(count) => *count += 1,
            None => {
                self.counts.insert(word.to_vec(), 1);
            }
        }
    }

    /// Every entry, in no particular order (table_list).
    pub fn list(&self) -> Vec<Entry<'_>> {
        self.counts
            .iter()
            .map(|(word, &count)| Entry {
                word: word.as_slice(),
                count,
            })
            .collect()
    }
}
