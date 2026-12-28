//! `java.util.Map`.

use std::fmt;
use std::rc::Rc;

use super::{Collection, Entry, JString, Object, Set, Throwable};

/// A `Map<K, V>`, whatever made it: `HashMap::new()`,
/// `LinkedHashMap::new()`, `EnumMap::new()`, [`Map::of`], or a
/// [`TreeMap`](super::TreeMap) with `.into()`. Copies are the same map.
///
/// A walk is in the JDK's order. Where that changes from run to run
/// ([`Map::of`] with two or more entries, a `HashMap` whose keys are enums or
/// objects without a `hashCode`) it stops the program.
///
/// With values that may be `null`, `V` is an `Option`, and `get` gives an
/// `Option` of one: `map.get(&k).flatten()`.
pub struct Map<K: Object, V: Object>(pub(super) Rc<dyn MapOps<K, V>>);

impl<K: Object, V: Object> Clone for Map<K, V> {
    fn clone(&self) -> Map<K, V> {
        Map(self.0.clone())
    }
}

/// What a kind of map does in its own way.
pub(super) trait MapOps<K: Object, V: Object> {
    fn class_name(&self) -> &'static str;

    fn size(&self) -> i32;
}

impl<K: Object, V: Object> Map<K, V> {
    /// `Map.of(k1, v1, k2, v2)`: `Map::of([(k1, v1), (k2, v2)])`. It cannot
    /// be changed and holds no `null`; `IllegalArgumentException: duplicate
    /// key: a`, thrown.
    pub fn of(entries: impl IntoIterator<Item = (K, V)>) -> Map<K, V> {
        super::fixed_map::map_of(entries.into_iter().collect())
    }

    /// `Map.ofEntries(e1, e2)`.
    pub fn of_entries(entries: impl IntoIterator<Item = Entry<K, V>>) -> Map<K, V> {
        let pairs = entries.into_iter().map(|e| (e.get_key(), e.get_value()));
        Map::of(pairs)
    }

    /// `Map.copyOf(map)`.
    pub fn copy_of(map: &Map<K, V>) -> Map<K, V> {
        super::fixed_map::map_copy_of(map)
    }

    /// `Map.entry(key, value)`: an entry that cannot be changed.
    pub fn entry(key: K, value: V) -> Entry<K, V> {
        super::fixed_map::entry(key, value)
    }

    /// `map.size()`.
    pub fn size(&self) -> i32 {
        self.0.size()
    }

    /// `map.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.0.size() == 0
    }

    /// `map.get(key)`: `None` when there is no such key.
    pub fn get(&self, _key: &K) -> Option<V> {
        todo!()
    }

    /// `map.getOrDefault(key, value)`.
    pub fn get_or_default(&self, _key: &K, _value: V) -> V {
        todo!()
    }

    /// `map.containsKey(key)`.
    pub fn contains_key(&self, _key: &K) -> bool {
        todo!()
    }

    /// `map.containsValue(value)`.
    pub fn contains_value(&self, _value: &V) -> bool {
        todo!()
    }

    /// `map.put(key, value)`: the value that was there.
    pub fn put(&self, _key: K, _value: V) -> Option<V> {
        todo!()
    }

    /// `map.putIfAbsent(key, value)`: the value that was there and stays.
    pub fn put_if_absent(&self, _key: K, _value: V) -> Option<V> {
        todo!()
    }

    /// `map.putAll(other)`.
    pub fn put_all(&self, _other: &Map<K, V>) {
        todo!()
    }

    /// `map.replace(key, value)`: only for a key that is there.
    pub fn replace(&self, _key: K, _value: V) -> Option<V> {
        todo!()
    }

    /// `map.remove(key)`: the value that was there.
    pub fn remove(&self, _key: &K) -> Option<V> {
        todo!()
    }

    /// `map.clear()`.
    pub fn clear(&self) {
        todo!()
    }

    /// `map.keySet()`: a view, whose removals change the map.
    pub fn key_set(&self) -> Set<K> {
        todo!()
    }

    /// `map.values()`: a view, whose removals change the map.
    pub fn values(&self) -> Collection<V> {
        todo!()
    }

    /// `map.entrySet()`: a view. `for e in map.entry_set() { e.get_key();
    /// e.get_value() }`.
    pub fn entry_set(&self) -> Set<Entry<K, V>> {
        todo!()
    }

    /// `map.forEach(action)`: `map.for_each(|k, v| { ..; Ok(()) })?`.
    pub fn for_each(
        &self,
        _action: impl FnMut(K, V) -> Result<(), Throwable>,
    ) -> Result<(), Throwable> {
        todo!()
    }

    /// `map.replaceAll(change)`: `map.replace_all(|k, v| Ok(v + 1))?`.
    pub fn replace_all(
        &self,
        _change: impl FnMut(K, V) -> Result<V, Throwable>,
    ) -> Result<(), Throwable> {
        todo!()
    }

    /// `map.merge(key, value, join)`: `map.merge(word, 1, |a, b|
    /// Ok(a.wrapping_add(b)))?`. A `join` that gives `None` (Java's `null`)
    /// removes the key.
    pub fn merge<R: Into<Option<V>>>(
        &self,
        _key: K,
        _value: V,
        _join: impl FnOnce(V, V) -> Result<R, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        todo!()
    }

    /// `map.compute(key, change)`: `change` gets the key and the value that
    /// is there, and gives the new one; `None` removes the key.
    pub fn compute<R: Into<Option<V>>>(
        &self,
        _key: K,
        _change: impl FnOnce(K, Option<V>) -> Result<R, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        todo!()
    }

    /// `map.computeIfPresent(key, change)`: as [`compute`](Map::compute), for
    /// a key that is there.
    pub fn compute_if_present<R: Into<Option<V>>>(
        &self,
        _key: K,
        _change: impl FnOnce(K, V) -> Result<R, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        todo!()
    }

    /// `map.computeIfAbsent(key, make)`: the value that is there, or the one
    /// `make` gives: `map.compute_if_absent(k, |_| Ok(ArrayList::new()))?`.
    pub fn compute_if_absent(
        &self,
        _key: K,
        _make: impl FnOnce(K) -> Result<V, Throwable>,
    ) -> Result<V, Throwable> {
        todo!()
    }

    /// `map.computeIfAbsent(key, make)` for a `make` that may give `null`:
    /// then nothing is added.
    pub fn compute_if_absent_or_null(
        &self,
        _key: K,
        _make: impl FnOnce(K) -> Result<Option<V>, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        todo!()
    }

    /// `map == other`: the same map.
    pub fn same(&self, other: &Map<K, V>) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }
}

/// `{a=1, b=2}`. Two maps are equal when their entries are.
impl<K: Object, V: Object> Object for Map<K, V> {
    fn class_name(&self) -> &str {
        self.0.class_name()
    }

    fn equals(&self, _other: &Map<K, V>) -> bool {
        todo!()
    }

    fn hash_code(&self) -> i32 {
        todo!()
    }

    fn to_jstring(&self) -> JString {
        todo!()
    }

    fn same(&self, other: &Map<K, V>) -> bool {
        self.same(other)
    }
}

impl<K: Object, V: Object> fmt::Debug for Map<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_jstring())
    }
}
