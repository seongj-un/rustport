//! `java.util.EnumMap` and `EnumSet`.

use super::{Enum, Map, Object, Set, Throwable, ToCollection};

/// Makes a `Map<K, V>` in the order of an enum's constants:
/// `EnumMap::new()`.
pub struct EnumMap;

#[allow(clippy::new_ret_no_self)]
impl EnumMap {
    /// `new EnumMap<>(Color.class)`.
    pub fn new<K: Enum, V: Object>() -> Map<K, V> {
        todo!()
    }

    /// `new EnumMap<>(map)`: `IllegalArgumentException` for an empty map
    /// that is no `EnumMap`.
    pub fn from<K: Enum, V: Object>(_map: &Map<K, V>) -> Result<Map<K, V>, Throwable> {
        todo!()
    }
}

/// Makes a `Set<T>` in the order of an enum's constants:
/// `EnumSet::none_of()`.
pub struct EnumSet;

impl EnumSet {
    /// `EnumSet.noneOf(Color.class)`.
    pub fn none_of<E: Enum>() -> Set<E> {
        todo!()
    }

    /// `EnumSet.allOf(Color.class)`.
    pub fn all_of<E: Enum>() -> Set<E> {
        todo!()
    }

    /// `EnumSet.of(a, b)`.
    pub fn of<E: Enum>(_elements: impl IntoIterator<Item = E>) -> Set<E> {
        todo!()
    }

    /// `EnumSet.range(from, to)`, both included.
    pub fn range<E: Enum>(_from: E, _to: E) -> Result<Set<E>, Throwable> {
        todo!()
    }

    /// `EnumSet.copyOf(c)`: `IllegalArgumentException` for an empty
    /// collection that is no `EnumSet`.
    pub fn copy_of<E: Enum>(_c: &impl ToCollection<E>) -> Result<Set<E>, Throwable> {
        todo!()
    }
}
