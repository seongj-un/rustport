//! Maps and sets that cannot be changed: `Map.of`, `Set.of` and those of
//! `Collections`.

use super::{Collection, Entry, Map, Object, Set};

/// `Set.of(elements)`.
pub(super) fn set_of<T: Object>(_elements: Vec<T>) -> Set<T> {
    todo!()
}

/// `Set.copyOf(c)`.
pub(super) fn set_copy_of<T: Object>(_c: &Collection<T>) -> Set<T> {
    todo!()
}

/// `Map.of(entries)`.
pub(super) fn map_of<K: Object, V: Object>(_entries: Vec<(K, V)>) -> Map<K, V> {
    todo!()
}

/// `Map.copyOf(map)`.
pub(super) fn map_copy_of<K: Object, V: Object>(_map: &Map<K, V>) -> Map<K, V> {
    todo!()
}

/// `Map.entry(key, value)`.
pub(super) fn entry<K: Object, V: Object>(_key: K, _value: V) -> Entry<K, V> {
    todo!()
}
