//! `java.util.HashMap` and `LinkedHashMap`.

use std::rc::Rc;

use super::entry::{Pair, SetValue};
use super::exceptions::concurrent_modification;
use super::hash_table::{Cursor, HashTable, Order, Streamed, spread};
use super::map::{By, Change, Each, Groups, MapOps, View, When, not_null};
use super::object::is_one;
use super::pipeline::Facts;
use super::red_black::NONE;
use super::stream_sources::{self, Start};
use super::{Entry, Iterator, Map, Object, Throwable, objects, unsupported};

/// Makes a `Map<K, V>` in the JDK's order of hash codes: `HashMap::new()`.
pub struct HashMap;

#[allow(clippy::new_ret_no_self)]
impl HashMap {
    /// `new HashMap<>()`.
    pub fn new<K: Object, V: Object>() -> Map<K, V> {
        Map(Rc::new(HashTable::new(Order::Bins)))
    }

    /// `new HashMap<>(capacity)`: `IllegalArgumentException` for a negative
    /// one. The order depends on it.
    pub fn with_capacity<K: Object, V: Object>(capacity: i32) -> Result<Map<K, V>, Throwable> {
        HashMap::with_load_factor(capacity, 0.75)
    }

    /// `new HashMap<>(capacity, loadFactor)`.
    pub fn with_load_factor<K: Object, V: Object>(
        capacity: i32,
        load_factor: f32,
    ) -> Result<Map<K, V>, Throwable> {
        let table = HashTable::with_load_factor(Order::Bins, capacity, load_factor)?;
        Ok(Map(Rc::new(table)))
    }

    /// `new HashMap<>(map)`.
    pub fn from<K: Object, V: Object>(map: &Map<K, V>) -> Map<K, V> {
        let copy = HashMap::new();
        copy.put_all(map);
        copy
    }
}

/// Makes a `Map<K, V>` in the order its keys came: `LinkedHashMap::new()`.
pub struct LinkedHashMap;

#[allow(clippy::new_ret_no_self)]
impl LinkedHashMap {
    /// `new LinkedHashMap<>()`.
    pub fn new<K: Object, V: Object>() -> Map<K, V> {
        Map(Rc::new(HashTable::new(Order::Came)))
    }

    /// `new LinkedHashMap<>(capacity)`: `IllegalArgumentException` for a
    /// negative one.
    pub fn with_capacity<K: Object, V: Object>(capacity: i32) -> Result<Map<K, V>, Throwable> {
        LinkedHashMap::with_load_factor(capacity, 0.75)
    }

    /// `new LinkedHashMap<>(capacity, loadFactor)`.
    pub fn with_load_factor<K: Object, V: Object>(
        capacity: i32,
        load_factor: f32,
    ) -> Result<Map<K, V>, Throwable> {
        LinkedHashMap::with_access_order(capacity, load_factor, false)
    }

    /// `new LinkedHashMap<>(capacity, loadFactor, byAccess)`: with `true` an
    /// entry goes to the end whenever it is used.
    pub fn with_access_order<K: Object, V: Object>(
        capacity: i32,
        load_factor: f32,
        by_access: bool,
    ) -> Result<Map<K, V>, Throwable> {
        let order = if by_access { Order::Used } else { Order::Came };
        let table = HashTable::with_load_factor(order, capacity, load_factor)?;
        Ok(Map(Rc::new(table)))
    }

    /// `new LinkedHashMap<>(map)`.
    pub fn from<K: Object, V: Object>(map: &Map<K, V>) -> Map<K, V> {
        let copy = LinkedHashMap::new();
        copy.put_all(map);
        copy
    }
}

impl<K: Object, V: Object> HashTable<K, V> {
    /// The entry of a key that is there, or the key's hash code.
    fn seek(&self, key: &K) -> Result<u32, (i32, bool)> {
        let hash = spread(key);
        match self.find(hash.0, key) {
            NONE => Err(hash),
            at => Ok(at),
        }
    }

    /// The entry of a key that is there. A map that never had an entry does
    /// not ask the key for its hash code.
    fn look_up(&self, key: &K) -> Option<u32> {
        match self.bins() {
            0 => None,
            _ => self.seek(key).ok(),
        }
    }

    /// A use of the entry at `at` that gives it a value, if there is one.
    fn use_entry(&self, at: u32, value: Option<V>) {
        if let Some(value) = value {
            self.pair(at).set_value(value);
        }
        self.touch(at);
    }
}

impl<K: Object, V: Object> MapOps<K, V> for HashTable<K, V> {
    fn class_name(&self) -> &'static str {
        match self.order {
            Order::Bins => "java.util.HashMap",
            _ => "java.util.LinkedHashMap",
        }
    }

    fn view_class(&self, view: View) -> &'static str {
        match (self.order, view) {
            (Order::Bins, View::Keys) => "java.util.HashMap$KeySet",
            (Order::Bins, View::Values) => "java.util.HashMap$Values",
            (Order::Bins, View::Entries) => "java.util.HashMap$EntrySet",
            (_, View::Keys) => "java.util.LinkedHashMap$LinkedKeySet",
            (_, View::Values) => "java.util.LinkedHashMap$LinkedValues",
            (_, View::Entries) => "java.util.LinkedHashMap$LinkedEntrySet",
        }
    }

    fn size(&self) -> i32 {
        self.len() as i32
    }

    fn find(&self, key: &K) -> Option<Rc<Pair<K, V>>> {
        self.look_up(key).map(|at| self.pair(at))
    }

    fn walk(self: Rc<Self>) -> Iterator<Rc<Pair<K, V>>> {
        Iterator::new(Cursor::new(self))
    }

    fn get(&self, key: &K) -> Option<V> {
        let at = self.look_up(key)?;
        self.touch(at);
        Some(self.value(at))
    }

    fn get_or_default(&self, key: &K, value: V) -> V {
        self.get(key).unwrap_or(value)
    }

    fn put(&self, key: K, value: V) -> Option<V> {
        match self.seek(&key) {
            Ok(at) => {
                let old = self.pair(at).set_value(value);
                self.touch(at);
                Some(old)
            }
            Err(hash) => {
                self.add(hash, key, value);
                None
            }
        }
    }

    fn put_if_absent(&self, key: K, value: V) -> Option<V> {
        match self.seek(&key) {
            Ok(at) => {
                let old = self.value(at);
                self.use_entry(at, old.is_null().then_some(value));
                Some(old)
            }
            Err(hash) => {
                self.add(hash, key, value);
                None
            }
        }
    }

    fn put_all(&self, other: &Map<K, V>) {
        let size = other.size();
        if size > 0 {
            self.reserve(size);
            self.put_each(other);
        }
    }

    fn replace(&self, key: K, value: V) -> Option<V> {
        let at = self.look_up(&key)?;
        let old = self.value(at);
        self.use_entry(at, Some(value));
        Some(old)
    }

    fn remove(&self, key: &K) -> Option<V> {
        let at = self.seek(key).ok()?;
        Some(self.take(at, true).value())
    }

    /// A value that is in the map itself is not asked, here and below.
    fn contains_value(self: Rc<Self>, value: &V) -> bool {
        let is_it = |pair: Rc<Pair<K, V>>| objects::equals(value, &pair.value());
        if self.varies() {
            return self.pairs().into_iter().any(is_it);
        }
        let found = self.follow(&mut |pair| if is_it(pair) { Err(()) } else { Ok(()) });
        found.is_err()
    }

    fn contains_entry(&self, entry: &Entry<K, V>) -> bool {
        let pair = MapOps::find(self, &entry.get_key());
        pair.is_some_and(|pair| objects::equals(&pair.value(), &entry.get_value()))
    }

    fn remove_entry(&self, entry: &Entry<K, V>) -> bool {
        let Ok(at) = self.seek(&entry.get_key()) else {
            return false;
        };
        let changes = self.changes();
        let is = objects::equals(&entry.get_value(), &self.value(at));
        if is {
            if self.changes() != changes {
                unsupported("an equals that changes the map which asks it");
            }
            self.take(at, true);
        }
        is
    }

    fn alter(
        &self,
        key: K,
        when: When,
        change: &mut Change<'_, V>,
    ) -> Result<Option<V>, Throwable> {
        if when == When::Present && self.bins() == 0 {
            return Ok(None);
        }
        let hash = spread(&key);
        if when != When::Present {
            self.make_room();
        }
        let at = self.find(hash.0, &key);
        let old = match at {
            NONE => None,
            _ => not_null(Some(self.value(at))),
        };
        match (when, &old) {
            (When::Absent, Some(_)) => {
                self.touch(at);
                return Ok(old);
            }
            (When::Present, None) => return Ok(None),
            _ => {}
        }
        let changes = self.changes();
        let new = not_null(change(old)?);
        if self.changes() != changes {
            return Err(concurrent_modification());
        }
        match &new {
            Some(value) if at == NONE => _ = self.add_computed(hash, key, value.clone()),
            Some(value) => self.use_entry(at, Some(value.clone())),
            None if at != NONE && when != When::Absent => {
                self.take(at, true);
            }
            None => {}
        }
        Ok(new)
    }

    fn clear(self: Rc<Self>) {
        self.remove_all_entries();
    }

    fn set_value(&self) -> SetValue {
        SetValue::WorksInTable
    }

    fn source(self: Rc<Self>, _view: View) -> Start<Rc<Pair<K, V>>> {
        match self.order {
            Order::Bins => (Box::new(Streamed::new(self)), Facts::default()),
            _ => stream_sources::of_map(self),
        }
    }

    fn each_of_view(self: Rc<Self>, action: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        self.walk_through(action)
    }

    fn varies(&self) -> bool {
        HashTable::varies(self)
    }

    fn in_any_order(self: Rc<Self>) -> Vec<Rc<Pair<K, V>>> {
        self.pairs()
    }

    fn groups(self: Rc<Self>) -> Option<Groups<K, V>> {
        let table = Rc::new(self.start_filling());
        Some(Groups {
            numbers: Map(table.clone()),
            fill: Box::new(move |came, value| self.take_all_of(&table, came, value)),
        })
    }

    fn wait(&self, waits: bool) {
        self.wait_for_entries(waits);
    }

    fn put_in_any_order(&self, pairs: Vec<(K, V)>, by: By) -> bool {
        if self.order == Order::Used && pairs.len() > 1 {
            return false;
        }
        let (mut added, mut met) = (Vec::new(), Vec::new());
        for (key, value) in pairs {
            if by == By::Merge {
                self.make_room();
            }
            match (self.seek(&key), by) {
                (Ok(at), _) => {
                    if !is_one(&key, &self.key(at)) {
                        met.push(at);
                    }
                    self.use_entry(at, Some(value));
                }
                (Err(hash), By::Put) => added.push(self.add(hash, key, value)),
                (Err(hash), By::Merge) => added.push(self.add_computed(hash, key, value)),
            }
        }
        added.sort_unstable();
        if met.iter().any(|at| added.binary_search(at).is_ok()) {
            return false;
        }
        self.came_in_any_order(&added);
        self.order == Order::Bins || added.len() < 2
    }
}
