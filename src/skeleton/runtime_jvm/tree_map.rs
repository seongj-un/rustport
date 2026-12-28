//! `java.util.TreeMap`, and `SortedMap` and `NavigableMap`.

use std::fmt;

use super::{Comparator, Entry, JString, Map, Object, Throwable, TreeSet};

/// A `TreeMap<K, V>` or a view of one (`headMap`, `descendingMap`): a
/// [`Map`] in the order of its keys. Keys are compared, never asked for
/// `equals`.
#[derive(Clone)]
pub struct TreeMap<K: Object, V: Object>(Map<K, V>);

impl<K: Object, V: Object> TreeMap<K, V> {
    /// `new TreeMap<>()`: in natural order.
    #[allow(clippy::new_without_default)]
    pub fn new() -> TreeMap<K, V> {
        todo!()
    }

    /// `new TreeMap<>(by)`.
    pub fn with_comparator(_by: &Comparator<K>) -> TreeMap<K, V> {
        todo!()
    }

    /// `new TreeMap<>(map)`: with the order of `map` when that is a
    /// `TreeMap`, else natural.
    pub fn from(_map: &Map<K, V>) -> TreeMap<K, V> {
        todo!()
    }

    /// `map.firstKey()`: `NoSuchElementException` for an empty map.
    pub fn first_key(&self) -> Result<K, Throwable> {
        todo!()
    }

    /// `map.lastKey()`.
    pub fn last_key(&self) -> Result<K, Throwable> {
        todo!()
    }

    /// `map.firstEntry()`: a copy that cannot be changed, as from all the
    /// methods here that give an entry.
    pub fn first_entry(&self) -> Option<Entry<K, V>> {
        todo!()
    }

    /// `map.lastEntry()`.
    pub fn last_entry(&self) -> Option<Entry<K, V>> {
        todo!()
    }

    /// `map.pollFirstEntry()`: takes it out.
    pub fn poll_first_entry(&self) -> Option<Entry<K, V>> {
        todo!()
    }

    /// `map.pollLastEntry()`: takes it out.
    pub fn poll_last_entry(&self) -> Option<Entry<K, V>> {
        todo!()
    }

    /// `map.floorKey(key)`: the last one up to `key`.
    pub fn floor_key(&self, _key: &K) -> Option<K> {
        todo!()
    }

    /// `map.ceilingKey(key)`: the first one from `key` on.
    pub fn ceiling_key(&self, _key: &K) -> Option<K> {
        todo!()
    }

    /// `map.higherKey(key)`: the first one after `key`.
    pub fn higher_key(&self, _key: &K) -> Option<K> {
        todo!()
    }

    /// `map.lowerKey(key)`: the last one before `key`.
    pub fn lower_key(&self, _key: &K) -> Option<K> {
        todo!()
    }

    /// `map.floorEntry(key)`.
    pub fn floor_entry(&self, _key: &K) -> Option<Entry<K, V>> {
        todo!()
    }

    /// `map.ceilingEntry(key)`.
    pub fn ceiling_entry(&self, _key: &K) -> Option<Entry<K, V>> {
        todo!()
    }

    /// `map.higherEntry(key)`.
    pub fn higher_entry(&self, _key: &K) -> Option<Entry<K, V>> {
        todo!()
    }

    /// `map.lowerEntry(key)`.
    pub fn lower_entry(&self, _key: &K) -> Option<Entry<K, V>> {
        todo!()
    }

    /// `map.descendingMap()`: a view in the other order.
    pub fn descending_map(&self) -> TreeMap<K, V> {
        todo!()
    }

    /// `map.navigableKeySet()`: a view.
    pub fn navigable_key_set(&self) -> TreeSet<K> {
        todo!()
    }

    /// `map.descendingKeySet()`: a view.
    pub fn descending_key_set(&self) -> TreeSet<K> {
        self.descending_map().navigable_key_set()
    }

    /// `map.headMap(to)`: a view of the keys before `to`.
    pub fn head_map(&self, to: &K) -> TreeMap<K, V> {
        self.head_map_to(to, false)
    }

    /// `map.headMap(to, inclusive)`.
    pub fn head_map_to(&self, _to: &K, _inclusive: bool) -> TreeMap<K, V> {
        todo!()
    }

    /// `map.tailMap(from)`: a view of the keys from `from` on.
    pub fn tail_map(&self, from: &K) -> TreeMap<K, V> {
        self.tail_map_from(from, true)
    }

    /// `map.tailMap(from, inclusive)`.
    pub fn tail_map_from(&self, _from: &K, _inclusive: bool) -> TreeMap<K, V> {
        todo!()
    }

    /// `map.subMap(from, to)`: a view of the keys from `from` up to but not
    /// including `to`; `IllegalArgumentException` when `from` is after `to`.
    pub fn sub_map(&self, from: &K, to: &K) -> Result<TreeMap<K, V>, Throwable> {
        self.sub_map_between(from, true, to, false)
    }

    /// `map.subMap(from, fromInclusive, to, toInclusive)`.
    pub fn sub_map_between(
        &self,
        _from: &K,
        _from_inclusive: bool,
        _to: &K,
        _to_inclusive: bool,
    ) -> Result<TreeMap<K, V>, Throwable> {
        todo!()
    }
}

impl<K: Object, V: Object> std::ops::Deref for TreeMap<K, V> {
    type Target = Map<K, V>;

    fn deref(&self) -> &Map<K, V> {
        &self.0
    }
}

impl<K: Object, V: Object> From<TreeMap<K, V>> for Map<K, V> {
    fn from(map: TreeMap<K, V>) -> Map<K, V> {
        map.0
    }
}

impl<K: Object, V: Object> Object for TreeMap<K, V> {
    fn class_name(&self) -> &str {
        self.0.class_name()
    }

    fn equals(&self, other: &TreeMap<K, V>) -> bool {
        self.0.equals(&other.0)
    }

    fn hash_code(&self) -> i32 {
        self.0.hash_code()
    }

    fn to_jstring(&self) -> JString {
        self.0.to_jstring()
    }

    fn same(&self, other: &TreeMap<K, V>) -> bool {
        self.0.same(&other.0)
    }
}

impl<K: Object, V: Object> fmt::Debug for TreeMap<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
