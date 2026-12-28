//! `java.util.Map.Entry`.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use super::exceptions::unsupported_operation;
use super::{Comparator, JString, Object, Throwable, hash};

/// A `Map.Entry<K, V>`. Copies are the same entry. One that comes from
/// `map.entrySet()` shows the value the map has now, and `set_value` changes
/// it there.
#[derive(Clone)]
pub struct Entry<K, V> {
    pub(super) data: Rc<Pair<K, V>>,
    /// `setValue` throws `UnsupportedOperationException`.
    pub(super) fixed: bool,
}

/// The key and value of an entry, which it may share with a map.
pub(super) struct Pair<K, V> {
    pub(super) key: RefCell<K>,
    pub(super) value: RefCell<V>,
}

/// Makes an `Entry<K, V>`: `SimpleEntry::new(key, value)`.
pub struct SimpleEntry;

#[allow(clippy::new_ret_no_self)]
impl SimpleEntry {
    /// `new AbstractMap.SimpleEntry<>(key, value)`.
    pub fn new<K: Object, V: Object>(key: K, value: V) -> Entry<K, V> {
        Entry::of(key, value, false)
    }
}

impl<K: Object, V: Object> Entry<K, V> {
    pub(super) fn of(key: K, value: V, fixed: bool) -> Entry<K, V> {
        let (key, value) = (RefCell::new(key), RefCell::new(value));
        Entry {
            data: Rc::new(Pair { key, value }),
            fixed,
        }
    }

    /// `e.getKey()`.
    pub fn get_key(&self) -> K {
        self.data.key.borrow().clone()
    }

    /// `e.getValue()`.
    pub fn get_value(&self) -> V {
        self.data.value.borrow().clone()
    }

    /// `e.setValue(value)`: the value that was there.
    pub fn set_value(&self, value: V) -> V {
        if self.fixed {
            unsupported_operation();
        }
        self.data.value.replace(value)
    }

    /// `e == other`: the same entry.
    pub fn same(&self, other: &Entry<K, V>) -> bool {
        Rc::ptr_eq(&self.data, &other.data)
    }

    /// `Map.Entry.comparingByKey()`.
    pub fn comparing_by_key() -> Comparator<Entry<K, V>> {
        Entry::comparing_by_key_with(&Comparator::natural_order())
    }

    /// `Map.Entry.comparingByValue()`.
    pub fn comparing_by_value() -> Comparator<Entry<K, V>> {
        Entry::comparing_by_value_with(&Comparator::natural_order())
    }

    /// `Map.Entry.comparingByKey(by)`.
    pub fn comparing_by_key_with(by: &Comparator<K>) -> Comparator<Entry<K, V>> {
        Comparator::comparing_with(|e: Entry<K, V>| Ok::<K, Throwable>(e.get_key()), by)
    }

    /// `Map.Entry.comparingByValue(by)`.
    pub fn comparing_by_value_with(by: &Comparator<V>) -> Comparator<Entry<K, V>> {
        Comparator::comparing_with(|e: Entry<K, V>| Ok::<V, Throwable>(e.get_value()), by)
    }
}

/// `key=value`. Two entries are equal when their keys and values are.
impl<K: Object, V: Object> Object for Entry<K, V> {
    fn class_name(&self) -> &str {
        "java.util.Map$Entry"
    }

    fn equals(&self, other: &Entry<K, V>) -> bool {
        self.get_key().equals(&other.get_key()) && self.get_value().equals(&other.get_value())
    }

    fn hash_code(&self) -> i32 {
        hash::of_entry(self.get_key().hash_code(), self.get_value().hash_code())
    }

    fn to_jstring(&self) -> JString {
        let key = self.get_key().to_jstring();
        key.concat("=").concat(self.get_value().to_jstring())
    }

    fn same(&self, other: &Entry<K, V>) -> bool {
        self.same(other)
    }
}

impl<K: Object, V: Object> fmt::Debug for Entry<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_jstring())
    }
}
