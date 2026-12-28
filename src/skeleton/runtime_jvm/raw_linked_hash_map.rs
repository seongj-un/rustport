//! What is under `java.util.LinkedHashMap` and `LinkedHashSet`.

use super::raw_hash_map::{Entry, RawHashMap, Walk};
use super::{Object, Throwable};

/// The entries of a `LinkedHashMap`, or of a `LinkedHashSet` with `()` for
/// the values, in the order in which they came. One made with
/// [`by_access`](RawLinkedHashMap::by_access) moves an entry to the end
/// whenever it is used.
pub struct RawLinkedHashMap<K, V> {
    map: RawHashMap<K, V>,
    /// The entries before and after each one, by its number.
    links: Vec<[Option<Entry>; 2]>,
    /// The first and the last entry.
    ends: [Option<Entry>; 2],
    by_access: bool,
    /// The moves of entries, which an iterator counts as changes.
    moves: u32,
}

impl<K: Object, V> Default for RawLinkedHashMap<K, V> {
    fn default() -> RawLinkedHashMap<K, V> {
        RawLinkedHashMap::over(RawHashMap::new(), false)
    }
}

impl<K: Object, V> RawLinkedHashMap<K, V> {
    /// `new LinkedHashMap<>()`, `new LinkedHashSet<>()`. The other
    /// constructors give the same order.
    pub fn new() -> RawLinkedHashMap<K, V> {
        RawLinkedHashMap::default()
    }

    /// `new LinkedHashMap<>(capacity, loadFactor, true)`: in the order of
    /// the last use.
    pub fn by_access(capacity: i32, load_factor: f32) -> Result<RawLinkedHashMap<K, V>, Throwable> {
        let map = RawHashMap::with_load_factor(capacity, load_factor)?;
        Ok(RawLinkedHashMap::over(map, true))
    }

    fn over(map: RawHashMap<K, V>, by_access: bool) -> RawLinkedHashMap<K, V> {
        RawLinkedHashMap {
            map,
            links: Vec::new(),
            ends: [None; 2],
            by_access,
            moves: 0,
        }
    }

    /// `map.size()`.
    pub fn size(&self) -> i32 {
        self.map.size()
    }

    /// `map.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Where the entry of `key` is. This is no use of it: `containsKey`.
    pub fn find(&self, key: &K) -> Option<Entry> {
        self.map.find(key)
    }

    /// `map.containsKey(key)`, `set.contains(key)`.
    pub fn contains_key(&self, key: &K) -> bool {
        self.find(key).is_some()
    }

    /// `map.get(key)`, a use of the entry.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let at = self.find(key)?;
        self.touch(at);
        Some(self.value(at))
    }

    /// What every use of an entry that is there does (`get`, `put`,
    /// `getOrDefault`, `putIfAbsent`, `replace`, `compute`, `merge`): with
    /// the order of access it goes to the end.
    pub fn touch(&mut self, at: Entry) {
        if self.by_access && self.ends[1] != Some(at) {
            self.unlink(at);
            self.link_last(at);
            self.moves = self.moves.wrapping_add(1);
        }
    }

    /// The key of an entry.
    pub fn key(&self, at: Entry) -> &K {
        self.map.key(at)
    }

    /// The value of an entry.
    pub fn value(&self, at: Entry) -> &V {
        self.map.value(at)
    }

    /// The value of an entry, to change it: `entry.setValue(value)`.
    pub fn value_mut(&mut self, at: Entry) -> &mut V {
        self.map.value_mut(at)
    }

    /// `map.put(key, value)`, `set.add(key)`: the value that was there. An
    /// entry that was there keeps its place. (`removeEldestEntry` is for the
    /// caller, after an entry was added: [`first`](Walk::first) is it.)
    pub fn put(&mut self, key: K, value: V) -> Option<V> {
        match self.find(&key) {
            Some(at) => {
                let old = std::mem::replace(self.value_mut(at), value);
                self.touch(at);
                Some(old)
            }
            None => {
                self.add(key, value);
                None
            }
        }
    }

    /// Adds a key that is not in the map, for `put`, `computeIfAbsent`,
    /// `compute` and `merge`.
    pub fn add(&mut self, key: K, value: V) -> Entry {
        let at = self.map.add(key, value);
        self.link_last(at);
        at
    }

    /// `map.remove(key)`, `set.remove(key)`: the entry that was there.
    pub fn remove(&mut self, key: &K) -> Option<(K, V)> {
        self.find(key).map(|at| self.remove_at(at))
    }

    /// `iterator.remove()`. The entry must be there.
    pub fn remove_at(&mut self, at: Entry) -> (K, V) {
        self.unlink(at);
        self.map.remove_at(at)
    }

    /// `map.clear()`.
    pub fn clear(&mut self) {
        self.map.clear();
        self.links.clear();
        self.ends = [None; 2];
    }

    /// The last entry: `map.lastEntry()`, `set.getLast()`.
    pub fn last(&self) -> Option<Entry> {
        self.ends[1]
    }

    /// The entries in order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let first = self.first();
        std::iter::successors(first, |at| self.after(*at)).map(|at| (self.key(at), self.value(at)))
    }

    fn link_last(&mut self, at: Entry) {
        let i = at.0 as usize;
        if self.links.len() <= i {
            self.links.resize(i + 1, [None; 2]);
        }
        let last = self.ends[1];
        self.links[i] = [last, None];
        match last {
            Some(last) => self.links[last.0 as usize][1] = Some(at),
            None => self.ends[0] = Some(at),
        }
        self.ends[1] = Some(at);
    }

    fn unlink(&mut self, at: Entry) {
        let [before, after] = self.links[at.0 as usize];
        match before {
            Some(before) => self.links[before.0 as usize][1] = after,
            None => self.ends[0] = after,
        }
        match after {
            Some(after) => self.links[after.0 as usize][0] = before,
            None => self.ends[1] = before,
        }
    }
}

impl<K: Object, V> Walk for RawLinkedHashMap<K, V> {
    fn first(&self) -> Option<Entry> {
        self.ends[0]
    }

    fn after(&self, at: Entry) -> Option<Entry> {
        self.links[at.0 as usize][1]
    }

    fn changes(&self) -> u32 {
        self.map.changes().wrapping_add(self.moves)
    }

    fn remove_walked(&mut self, at: Entry) {
        self.remove_at(at);
    }
}

/// `map.clone()`.
impl<K: Object + Clone, V: Clone> Clone for RawLinkedHashMap<K, V> {
    fn clone(&self) -> RawLinkedHashMap<K, V> {
        let mut copy = RawLinkedHashMap::over(RawHashMap::new(), self.by_access);
        for (key, value) in self.iter() {
            copy.add(key.clone(), value.clone());
        }
        copy
    }
}
