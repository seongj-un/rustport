//! Maps and sets that cannot be changed: `Map.of`, `Set.of` and those of
//! `Collections`.

use super::exceptions::unsupported_operation;
use super::{Collection, Entry, Iterate, Iterator, Map, Object, Set, Throwable};

/// The iterator of an unmodifiable view.
pub(super) fn read_only_iterator<T: 'static>(it: Iterator<T>) -> Iterator<T> {
    Iterator::new(ReadOnlyIterator(it))
}

struct ReadOnlyIterator<T>(Iterator<T>);

impl<T> Iterate<T> for ReadOnlyIterator<T> {
    fn has_next(&self) -> bool {
        self.0.has_next()
    }

    fn next(&self) -> Result<T, Throwable> {
        self.0.next()
    }

    fn remove(&self) -> Result<(), Throwable> {
        unsupported_operation()
    }
}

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
