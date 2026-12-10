//! Go's `maps`: `Keys` and `Values`, as `Vec`s in no set order (Go's map
//! order is random, so output that depends on it is outside stage 4; sort
//! them with `go::slices::sorted`).

use std::collections::HashMap;
use std::hash::BuildHasher;

/// `maps.Keys(m)`.
pub fn keys<K: Clone, V, S: BuildHasher>(m: &HashMap<K, V, S>) -> Vec<K> {
    m.keys().cloned().collect()
}

/// `maps.Values(m)`.
pub fn values<K, V: Clone, S: BuildHasher>(m: &HashMap<K, V, S>) -> Vec<V> {
    m.values().cloned().collect()
}
