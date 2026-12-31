//! `java.util.Map.Entry`.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use super::erased::{Erased, Family};
use super::exceptions::unsupported_operation;
use super::{Comparator, JString, Object, Throwable, hash, throw, unsupported};

/// A `Map.Entry<K, V>`. Copies are the same entry. One that comes from
/// `map.entrySet()` shows the value the map has now, and `set_value` changes
/// it there.
#[derive(Clone)]
pub struct Entry<K, V> {
    data: Rc<Pair<K, V>>,
    set: SetValue,
    /// The object that this one is, where that is not the one of the map.
    itself: Option<Rc<()>>,
}

/// What `setValue` does: it changes the entry, or it throws an
/// `UnsupportedOperationException`, whose message `Map.entry` and `Map.of`
/// give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SetValue {
    Works,
    /// The same in an entry of a `HashMap` or an `EnumMap`. Their `equals`
    /// alone does not ask a key or a value about itself.
    WorksInTable,
    Throws,
    /// The same in an entry of a view that cannot change the map: each walk
    /// makes other ones, and an `equals` does not ask one about itself.
    ThrowsInView,
    /// The same in an entry of `partitioningBy`: each walk makes other ones.
    ThrowsAnew,
    /// Each walk makes other ones here too.
    ThrowsNotSupported,
}

/// The key and value of an entry, which it may share with a map.
pub(super) struct Pair<K, V> {
    key: RefCell<K>,
    value: RefCell<V>,
    state: Cell<State>,
}

/// An entry of a table, or its free place.
pub(super) type Slot<K, V> = Option<Rc<Pair<K, V>>>;

/// Whether an entry still is in its map. Only those of an `EnumMap` show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    There,
    /// The map removed the key: the value is `null`.
    Gone,
    /// An iterator removed it. The entry which that iterator gave throws
    /// then, and others show `null`; here they are one, so any use stops.
    Removed,
}

impl<K: Clone, V: Clone> Pair<K, V> {
    pub(super) fn new(key: K, value: V) -> Rc<Pair<K, V>> {
        Rc::new(Pair {
            key: RefCell::new(key),
            value: RefCell::new(value),
            state: Cell::new(State::There),
        })
    }

    pub(super) fn state(&self) -> State {
        self.state.get()
    }

    pub(super) fn set_state(&self, state: State) {
        self.state.set(state);
    }

    pub(super) fn key(&self) -> K {
        self.key.borrow().clone()
    }

    pub(super) fn value(&self) -> V {
        self.value.borrow().clone()
    }

    /// The value that was there.
    pub(super) fn set_value(&self, value: V) -> V {
        self.value.replace(value)
    }

    /// Becomes the entry `other`, as in a `TreeMap` that `remove` changes.
    pub(super) fn become_copy_of(&self, other: &Pair<K, V>) {
        self.key.replace(other.key());
        self.value.replace(other.value());
    }
}

/// Makes an `Entry<K, V>`: `SimpleEntry::new(key, value)`.
pub struct SimpleEntry;

#[allow(clippy::new_ret_no_self)]
impl SimpleEntry {
    /// `new AbstractMap.SimpleEntry<>(key, value)`.
    pub fn new<K: Object, V: Object>(key: K, value: V) -> Entry<K, V> {
        Entry::over(Pair::new(key, value), SetValue::Works)
    }
}

impl<K: Object, V: Object> Entry<K, V> {
    pub(super) fn over(data: Rc<Pair<K, V>>, set: SetValue) -> Entry<K, V> {
        let is_anew = match set {
            SetValue::Works | SetValue::WorksInTable | SetValue::Throws => false,
            SetValue::ThrowsInView | SetValue::ThrowsAnew | SetValue::ThrowsNotSupported => true,
        };
        let itself = is_anew.then(|| Rc::new(()));
        Entry { data, set, itself }
    }

    /// `new AbstractMap.SimpleImmutableEntry<>(entry)`: a copy that cannot
    /// be changed.
    pub(super) fn copy_of(pair: &Pair<K, V>) -> Entry<K, V> {
        Entry::over(Pair::new(pair.key(), pair.value()), SetValue::Throws)
    }

    /// `e.getKey()`.
    pub fn get_key(&self) -> K {
        self.check();
        self.data.key()
    }

    /// `e.getValue()`.
    pub fn get_value(&self) -> V {
        self.check();
        match self.data.state() {
            State::Gone => {
                V::null().unwrap_or_else(|| unsupported("the value of a removed EnumMap entry"))
            }
            _ => self.data.value(),
        }
    }

    fn check(&self) {
        if self.data.state() == State::Removed {
            unsupported("an EnumMap entry that an iterator removed");
        }
    }

    /// `e.setValue(value)`: the value that was there.
    pub fn set_value(&self, value: V) -> V {
        match self.set {
            SetValue::Works | SetValue::WorksInTable => {
                self.check();
                if self.data.state() == State::Gone {
                    unsupported("setValue on an EnumMap entry whose key the map removed");
                }
                self.data.set_value(value)
            }
            SetValue::Throws | SetValue::ThrowsInView | SetValue::ThrowsAnew => {
                unsupported_operation()
            }
            SetValue::ThrowsNotSupported => throw(Throwable::new(
                "java.lang.UnsupportedOperationException",
                "not supported",
            )),
        }
    }

    /// What `equals` asks of its key and its value.
    pub(super) fn asks_for<T: Object>(&self) -> fn(&T, &T) -> bool {
        match self.set {
            SetValue::WorksInTable => super::objects::equals,
            _ => T::equals,
        }
    }

    /// Where its key and value are.
    pub(super) fn data_address(&self) -> *const () {
        Rc::as_ptr(&self.data).cast()
    }

    /// `e == other`: the same entry.
    pub fn same(&self, other: &Entry<K, V>) -> bool {
        let itself = |entry: &Entry<K, V>| entry.itself.as_ref().map(Rc::as_ptr);
        Rc::ptr_eq(&self.data, &other.data) && itself(self) == itself(other)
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
        let knows_itself = matches!(self.set, SetValue::WorksInTable | SetValue::ThrowsInView);
        if knows_itself && self.same(other) {
            return true;
        }
        let (key, value) = (self.asks_for(), self.asks_for());
        key(&self.get_key(), &other.get_key()) && value(&self.get_value(), &other.get_value())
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

    fn erased(&self) -> Option<Erased> {
        Erased::entry(self.clone())
    }

    fn narrowed(held: &Erased) -> Option<Entry<K, V>> {
        (held.family() == Family::Entry).then(|| held.give("Map.Entry"))
    }
}

impl<K: Object, V: Object> fmt::Debug for Entry<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_jstring())
    }
}
