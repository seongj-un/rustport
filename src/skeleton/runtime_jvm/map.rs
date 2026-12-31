//! `java.util.Map`.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use super::entry::{Pair, SetValue};
use super::erased::{Erased, Family};
use super::exceptions::{null_pointer, unsupported_operation};
use super::stream_sources::{self, Start};
use super::views;
use super::{
    Collection, Comparator, Entry, Iterator, JString, Object, OrThrow, Set, Throwable, attempt,
    fixed_map, throw, unsupported,
};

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

/// A view of a map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Keys,
    Values,
    Entries,
}

/// For which keys the function of `compute` and those like it is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    Always,
    Absent,
    Present,
}

/// What a function makes of the value a key has, if it is not `null`.
pub(super) type Change<'a, V> = dyn FnMut(Option<V>) -> Result<Option<V>, Throwable> + 'a;
pub(super) type Each<'a, K, V> = dyn FnMut(Rc<Pair<K, V>>) -> Result<(), Throwable> + 'a;

/// What a kind of map does in its own way. What is written here is as in
/// `Map` and `AbstractMap`. No method runs code of the program (`equals`, a
/// closure) while anything is borrowed.
pub(super) trait MapOps<K: Object, V: Object>: 'static {
    fn class_name(&self) -> &'static str;

    fn view_class(&self, view: View) -> &'static str;

    fn size(&self) -> i32;

    fn is_empty(&self) -> bool {
        self.size() == 0
    }

    /// The entry of a key. In the order of use this is no use of it.
    fn find(&self, key: &K) -> Option<Rc<Pair<K, V>>>;

    fn walk(self: Rc<Self>) -> Iterator<Rc<Pair<K, V>>>;

    fn put(&self, key: K, value: V) -> Option<V>;

    /// `Some` when the key was there, also with the value `null`.
    fn remove(&self, key: &K) -> Option<V>;

    /// `remove` of the key set.
    fn remove_key(&self, key: &K) -> bool {
        self.remove(key).is_some()
    }

    /// `contains` of the entry set. It is the value in the map that is asked.
    fn contains_entry(&self, entry: &Entry<K, V>) -> bool {
        let pair = self.find(&entry.get_key());
        pair.is_some_and(|pair| pair.value().equals(&entry.get_value()))
    }

    /// `remove` of the entry set: when the key has that value.
    fn remove_entry(&self, entry: &Entry<K, V>) -> bool {
        self.contains_entry(entry) && self.remove(&entry.get_key()).is_some()
    }

    fn get(&self, key: &K) -> Option<V> {
        self.find(key).map(|pair| pair.value())
    }

    /// `getOrDefault`, which looks twice for a key that is not there.
    fn get_or_default(&self, key: &K, value: V) -> V {
        let there = not_null(self.get(key)).or_else(|| Some(self.find(key)?.value()));
        there.unwrap_or(value)
    }

    fn contains_value(self: Rc<Self>, value: &V) -> bool {
        self.has_value(&|there| value.equals(there))
    }

    /// `equals`, for a map that does not have that of `AbstractMap`.
    fn own_equals(&self, _other: &Map<K, V>) -> Option<bool> {
        None
    }

    /// Whether `is_it` is so for a value.
    fn has_value(self: Rc<Self>, is_it: &dyn Fn(&V) -> bool) -> bool {
        let is_it = |pair: Rc<Pair<K, V>>| is_it(&pair.value());
        match self.varies() {
            true => self.in_any_order().into_iter().any(is_it),
            false => self.walk().into_iter().any(is_it),
        }
    }

    /// `remove` of the values: the first entry with the value.
    fn remove_value(self: Rc<Self>, value: &V) -> bool {
        self.remove_first(&|there| value.equals(there))
    }

    /// Removes the first entry for whose value `is_it` is so.
    fn remove_first(self: Rc<Self>, is_it: &dyn Fn(&V) -> bool) -> bool {
        let it = self.walk();
        for pair in &it {
            if is_it(&pair.value()) {
                it.remove().or_throw();
                return true;
            }
        }
        false
    }

    fn put_if_absent(&self, key: K, value: V) -> Option<V> {
        match not_null(self.get(&key)) {
            Some(old) => Some(old),
            None => self.put(key, value),
        }
    }

    fn put_all(&self, other: &Map<K, V>) {
        self.put_each(other);
    }

    /// Puts the entries of `other` one by one.
    fn put_each(&self, other: &Map<K, V>) {
        if other.0.varies() {
            let pairs = other.0.clone().in_any_order().into_iter();
            let entries = pairs.map(|pair| (pair.key(), pair.value()));
            if self.put_in_any_order(entries.collect(), By::Put) {
                return;
            }
        }
        for pair in other.0.clone().walk() {
            self.put(pair.key(), pair.value());
        }
    }

    fn replace(&self, key: K, value: V) -> Option<V> {
        if not_null(self.get(&key)).is_none() {
            self.find(&key)?;
        }
        self.put(key, value)
    }

    /// `compute`, `computeIfAbsent`, `computeIfPresent` and `merge`.
    fn alter(
        &self,
        key: K,
        when: When,
        change: &mut Change<'_, V>,
    ) -> Result<Option<V>, Throwable> {
        let old = self.get(&key);
        let there = old.is_some();
        let old = not_null(old);
        match (when, &old) {
            (When::Absent, Some(_)) => return Ok(old),
            (When::Present, None) => return Ok(None),
            _ => {}
        }
        let new = not_null(change(old)?);
        match &new {
            Some(value) => {
                self.put(key, value.clone());
            }
            None if there && when != When::Absent => {
                self.remove(&key);
            }
            None => {}
        }
        Ok(new)
    }

    fn clear(self: Rc<Self>) {
        let it = self.walk();
        for _ in &it {
            it.remove().or_throw();
        }
    }

    /// `forEach` and `replaceAll`.
    fn for_each(self: Rc<Self>, action: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        self.each_of_view(action)
    }

    /// `replaceAll`.
    fn replace_all(self: Rc<Self>, change: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        self.for_each(change)
    }

    /// What a stream of a view takes its entries from.
    fn source(self: Rc<Self>, _view: View) -> Start<Rc<Pair<K, V>>> {
        stream_sources::of_map(self)
    }

    /// `forEach` of a view.
    fn each_of_view(self: Rc<Self>, action: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        super::collection::each(&self.walk(), action)
    }

    /// The order of the keys, for a sorted map: `None` in it is the natural
    /// one.
    fn order(&self) -> Option<Option<Comparator<K>>> {
        None
    }

    /// Whether a walk stops, since the JDK's order changes from run to run.
    fn varies(&self) -> bool {
        false
    }

    /// The entries of a map that varies.
    fn in_any_order(self: Rc<Self>) -> Vec<Rc<Pair<K, V>>> {
        self.walk().into_iter().collect()
    }

    /// What a `groupingBy` needs to fill this map, which is empty; `None`
    /// for a kind it cannot fill.
    fn groups(self: Rc<Self>) -> Option<Groups<K, V>> {
        None
    }

    /// Says that a collector keeps entries for this map, or that they come
    /// now.
    fn wait(&self, _waits: bool) {}

    /// Puts entries whose order changes from run to run. `false` when this
    /// map would show it.
    fn put_in_any_order(&self, _entries: Vec<(K, V)>, _by: By) -> bool {
        false
    }

    /// Fills an empty sorted map all at once with entries that are in its
    /// own order; `false` when it is not empty or `order` is another.
    fn fill_sorted(
        &self,
        _order: &Option<Comparator<K>>,
        _entries: &dyn Fn() -> Vec<(K, V)>,
    ) -> bool {
        false
    }

    /// What `setValue` does on an entry of the entry set.
    fn set_value(&self) -> SetValue {
        SetValue::Works
    }

    /// Whether `toArray` of the entry set, and by that a list made from it,
    /// has copies of the entries.
    fn copies_entries(&self) -> bool {
        false
    }

    /// How the views of a map that cannot be changed refuse a removal.
    fn refusal(&self) -> Option<Refusal> {
        None
    }

    /// The views of a map that has other objects for them.
    fn own_views(self: Rc<Self>) -> Option<Views<K, V>> {
        None
    }

    /// What `merge` throws for a `null`.
    fn refuse_null(&self, _key: &K) -> ! {
        match self.refusal() {
            Some(_) => unsupported_operation(),
            None => null_pointer(),
        }
    }

    /// The map this is an unmodifiable view of.
    fn viewed(&self) -> Option<Map<K, V>> {
        None
    }

    /// Whether the JDK has only one object of this class and content, as
    /// `Map.of()`.
    fn is_shared(&self) -> bool {
        false
    }
}

/// What puts entries into a map. A `HashMap` grows after a `put` and before
/// a `merge`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Put,
    Merge,
}

/// A `groupingBy` knows the value of a key only at its end, and the JDK's
/// map has something else in its place until then. So the keys go to another
/// map of the same kind first, and at the end to the same places in the real
/// one, which is [`Unfilled`] until then.
pub(super) struct Groups<K: Object, V: Object> {
    /// The keys, with a number for each.
    pub(super) numbers: Map<K, i32>,
    /// Gives the real map its entries. It asks for the value of each number
    /// in the order of a walk.
    pub(super) fill: Box<Fill<V>>,
}

pub(super) type Fill<V> =
    dyn FnOnce(Came, &mut dyn FnMut(i32) -> Result<V, Throwable>) -> Result<(), Throwable>;

/// How the elements of a `groupingBy` came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Came {
    InOrder,
    /// In an order that changes from run to run.
    InAnyOrder {
        /// Whether one of them had a key that was there.
        again: bool,
    },
}

/// What is at work on a map: a `groupingBy`, or another collector that keeps
/// what comes in no fixed order. The JDK's map shows what there is so far,
/// also after an exception, and this one has none of it. So the program stops
/// when it asks.
#[derive(Debug, Default)]
pub(super) struct Unfilled(Cell<Option<&'static str>>);

impl Unfilled {
    pub(super) fn start(&self, by: &'static str) {
        self.check();
        self.0.set(Some(by));
    }

    pub(super) fn end(&self) {
        self.0.set(None);
    }

    /// For whatever looks at the map or changes it.
    pub(super) fn check(&self) {
        if let Some(by) = self.0.get() {
            unsupported(&format!("a map that is used before {by} has filled it"));
        }
    }

    /// The same for a collector whose elements come in no fixed order.
    pub(super) fn wait(&self, waits: bool) {
        match waits {
            true => self.start("a collect in an order that changes from run to run"),
            false => self.end(),
        }
    }
}

/// How the views of a map that cannot be changed refuse a removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    /// When there is something to remove.
    Found,
    /// Always.
    Always,
}

/// The keys, the values and the entries.
pub(super) type Views<K, V> = (Set<K>, Collection<V>, Set<Entry<K, V>>);

/// A value that is there and not `null`.
pub(super) fn not_null<V: Object>(value: Option<V>) -> Option<V> {
    value.filter(|value| !value.is_null())
}

/// Whether `is` holds, where a `null` that a sorted map does not take is no,
/// and a key that has no order.
pub(super) fn holds(is: impl FnOnce() -> bool) -> bool {
    const NO: [&str; 2] = [
        "java.lang.NullPointerException",
        "java.lang.ClassCastException",
    ];
    match attempt(|| Ok(is())) {
        Ok(is) => is,
        Err(e) if NO.iter().any(|class| e.is_instance(class)) => false,
        Err(e) => throw(e),
    }
}

impl<K: Object, V: Object> Map<K, V> {
    /// `Map.of(k1, v1, k2, v2)`: `Map::of([(k1, v1), (k2, v2)])`. It cannot
    /// be changed and holds no `null`; `IllegalArgumentException: duplicate
    /// key: a`, thrown.
    pub fn of(entries: impl IntoIterator<Item = (K, V)>) -> Map<K, V> {
        fixed_map::map_of(entries.into_iter().collect())
    }

    /// `Map.ofEntries(e1, e2)`.
    pub fn of_entries(entries: impl IntoIterator<Item = Entry<K, V>>) -> Map<K, V> {
        let pairs = entries.into_iter().map(|e| (e.get_key(), e.get_value()));
        Map::of(pairs)
    }

    /// `Map.copyOf(map)`.
    pub fn copy_of(map: &Map<K, V>) -> Map<K, V> {
        fixed_map::map_copy_of(map)
    }

    /// `Map.entry(key, value)`: an entry that cannot be changed.
    pub fn entry(key: K, value: V) -> Entry<K, V> {
        fixed_map::entry(key, value)
    }

    /// `map.size()`.
    pub fn size(&self) -> i32 {
        self.0.size()
    }

    /// `map.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `map.get(key)`: `None` when there is no such key.
    pub fn get(&self, key: &K) -> Option<V> {
        self.0.get(key)
    }

    /// `map.getOrDefault(key, value)`.
    pub fn get_or_default(&self, key: &K, value: V) -> V {
        self.0.get_or_default(key, value)
    }

    /// `map.containsKey(key)`.
    pub fn contains_key(&self, key: &K) -> bool {
        self.0.find(key).is_some()
    }

    /// `map.containsValue(value)`.
    pub fn contains_value(&self, value: &V) -> bool {
        self.0.clone().contains_value(value)
    }

    /// `map.put(key, value)`: the value that was there.
    pub fn put(&self, key: K, value: V) -> Option<V> {
        self.0.put(key, value)
    }

    /// `map.putIfAbsent(key, value)`: the value that was there and stays.
    pub fn put_if_absent(&self, key: K, value: V) -> Option<V> {
        self.0.put_if_absent(key, value)
    }

    /// `map.putAll(other)`.
    pub fn put_all(&self, other: &Map<K, V>) {
        self.0.put_all(other);
    }

    /// `map.replace(key, value)`: only for a key that is there.
    pub fn replace(&self, key: K, value: V) -> Option<V> {
        self.0.replace(key, value)
    }

    /// `map.remove(key)`: the value that was there.
    pub fn remove(&self, key: &K) -> Option<V> {
        self.0.remove(key)
    }

    /// `map.clear()`.
    pub fn clear(&self) {
        self.0.clone().clear();
    }

    /// `map.keySet()`: a view, whose removals change the map.
    pub fn key_set(&self) -> Set<K> {
        match self.0.clone().own_views() {
            Some((keys, _, _)) => keys,
            None => Set(views::keys(self.0.clone())),
        }
    }

    /// `map.values()`: a view, whose removals change the map.
    pub fn values(&self) -> Collection<V> {
        match self.0.clone().own_views() {
            Some((_, values, _)) => values,
            None => Collection(views::values(self.0.clone())),
        }
    }

    /// `map.entrySet()`: a view. `for e in map.entry_set() { e.get_key();
    /// e.get_value() }`.
    pub fn entry_set(&self) -> Set<Entry<K, V>> {
        match self.0.clone().own_views() {
            Some((_, _, entries)) => entries,
            None => Set(views::entries(self.0.clone())),
        }
    }

    /// `map.forEach(action)`: `map.for_each(|k, v| { ..; Ok(()) })?`.
    pub fn for_each(
        &self,
        mut action: impl FnMut(K, V) -> Result<(), Throwable>,
    ) -> Result<(), Throwable> {
        let action = &mut |pair: Rc<Pair<K, V>>| action(pair.key(), pair.value());
        self.0.clone().for_each(action)
    }

    /// `map.replaceAll(change)`: `map.replace_all(|k, v| Ok(v + 1))?`.
    pub fn replace_all(
        &self,
        mut change: impl FnMut(K, V) -> Result<V, Throwable>,
    ) -> Result<(), Throwable> {
        self.0.clone().replace_all(&mut |pair| {
            let value = change(pair.key(), pair.value())?;
            pair.set_value(value);
            Ok(())
        })
    }

    /// `map.merge(key, value, join)`: `map.merge(word, 1, |a, b|
    /// Ok(a.wrapping_add(b)))?`. A `join` that gives `None` (Java's `null`)
    /// removes the key.
    pub fn merge<R: Into<Option<V>>>(
        &self,
        key: K,
        value: V,
        join: impl FnOnce(V, V) -> Result<R, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        if value.is_null() {
            self.0.refuse_null(&key);
        }
        let mut given = Some((value, join));
        self.0.alter(key, When::Always, &mut |old| {
            let Some((value, join)) = given.take() else {
                return Ok(old);
            };
            match old {
                Some(old) => Ok(join(old, value)?.into()),
                None => Ok(Some(value)),
            }
        })
    }

    /// `map.compute(key, change)`: `change` gets the key and the value that
    /// is there, and gives the new one; `None` removes the key.
    pub fn compute<R: Into<Option<V>>>(
        &self,
        key: K,
        change: impl FnOnce(K, Option<V>) -> Result<R, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        self.alter(key, When::Always, |key, old| Ok(change(key, old)?.into()))
    }

    /// `map.computeIfPresent(key, change)`: as [`compute`](Map::compute), for
    /// a key that is there.
    pub fn compute_if_present<R: Into<Option<V>>>(
        &self,
        key: K,
        change: impl FnOnce(K, V) -> Result<R, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        self.alter(key, When::Present, |key, old| match old {
            Some(old) => Ok(change(key, old)?.into()),
            None => Ok(None),
        })
    }

    /// `map.computeIfAbsent(key, make)`: the value that is there, or the one
    /// `make` gives: `map.compute_if_absent(k, |_| Ok(ArrayList::new()))?`.
    pub fn compute_if_absent(
        &self,
        key: K,
        make: impl FnOnce(K) -> Result<V, Throwable>,
    ) -> Result<V, Throwable> {
        let value = self.alter(key, When::Absent, |key, _| Ok(Some(make(key)?)))?;
        Ok(value
            .or_else(V::null)
            .unwrap_or_else(|| unsupported("the null of a computeIfAbsent that made a value")))
    }

    /// `map.computeIfAbsent(key, make)` for a `make` that may give `null`:
    /// then nothing is added.
    pub fn compute_if_absent_or_null(
        &self,
        key: K,
        make: impl FnOnce(K) -> Result<Option<V>, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        self.alter(key, When::Absent, |key, _| make(key))
    }

    fn alter(
        &self,
        key: K,
        when: When,
        change: impl FnOnce(K, Option<V>) -> Result<Option<V>, Throwable>,
    ) -> Result<Option<V>, Throwable> {
        let mut given = Some((key.clone(), change));
        self.0.alter(key, when, &mut |old| match given.take() {
            Some((key, change)) => change(key, old),
            None => Ok(old),
        })
    }

    /// The entries where their order does not matter.
    pub(super) fn any_order(&self) -> Box<dyn std::iter::Iterator<Item = Rc<Pair<K, V>>>> {
        match self.0.varies() {
            true => Box::new(self.0.clone().in_any_order().into_iter()),
            false => Box::new(self.0.clone().walk().into_iter()),
        }
    }

    /// `map == other`: the same map.
    pub fn same(&self, other: &Map<K, V>) -> bool {
        let (a, b) = (&self.0, &other.0);
        std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b))
            || a.is_shared() && b.is_shared() && a.class_name() == b.class_name()
    }
}

/// `{a=1, b=2}`. Two maps are equal when their entries are.
impl<K: Object, V: Object> Object for Map<K, V> {
    fn class_name(&self) -> &str {
        self.0.class_name()
    }

    fn equals(&self, other: &Map<K, V>) -> bool {
        if self.same(other) {
            return true;
        }
        if let Some(map) = self.0.viewed() {
            return map.equals(other);
        }
        if let Some(equal) = self.0.own_equals(other) {
            return equal;
        }
        let is_there = |pair: Rc<Pair<K, V>>| {
            let (key, value) = (pair.key(), pair.value());
            match not_null(other.0.get(&key)) {
                Some(there) => value.equals(&there),
                None => value.is_null() && other.contains_key(&key),
            }
        };
        other.size() == self.size() && holds(|| self.any_order().all(is_there))
    }

    fn hash_code(&self) -> i32 {
        let hashes = self
            .any_order()
            .map(|pair| Entry::over(pair, SetValue::Throws).hash_code());
        hashes.fold(0, i32::wrapping_add)
    }

    fn to_jstring(&self) -> JString {
        let mut this = self.clone();
        while let Some(of) = this.0.viewed() {
            this = of;
        }
        fn add<T: Object, M: Object>(text: &super::StringBuilder, x: &T, this: &M) {
            match super::object::is_held(x, || this.erased()) {
                true => text.append("(this Map)"),
                false => text.append(x),
            };
        }
        let text = super::StringBuilder::from_text("{");
        for (i, pair) in self.0.clone().walk().into_iter().enumerate() {
            if i > 0 {
                text.append(", ");
            }
            add(&text, &pair.key(), &this);
            text.append("=");
            add(&text, &pair.value(), &this);
        }
        text.append("}").to_jstring()
    }

    fn same(&self, other: &Map<K, V>) -> bool {
        self.same(other)
    }

    fn erased(&self) -> Option<Erased> {
        Erased::map(self.clone())
    }

    fn narrowed(held: &Erased) -> Option<Map<K, V>> {
        (held.family() == Family::Map).then(|| held.give("Map"))
    }
}

impl<K: Object, V: Object> fmt::Debug for Map<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_jstring())
    }
}
