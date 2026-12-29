//! `java.util.TreeMap`, and `SortedMap` and `NavigableMap`.

use std::fmt;
use std::rc::Rc;

use super::erased::{Erased, Family};
use super::exceptions::no_such_element;
use super::red_black::{LEFT, RIGHT};
use super::sorted_set::SortedKeys;
use super::sub_map::{Bound, SortedOps};
use super::tree::Tree;
use super::{Comparator, Entry, JString, Map, Object, OrThrow, Throwable, TreeSet};

/// A `TreeMap<K, V>` or a view of one (`headMap`, `descendingMap`): a
/// [`Map`] in the order of its keys. Keys are compared, never asked for
/// `equals`.
#[derive(Clone)]
pub struct TreeMap<K: Object, V: Object>(pub(super) Map<K, V>, Rc<dyn SortedOps<K, V>>);

/// What `new TreeMap<>(map)` takes: any map. The keys' order is that of the
/// map when its type says that it has one.
pub trait ToMap<K: Object, V: Object> {
    /// The same map as a [`Map`].
    fn to_map(&self) -> Map<K, V>;

    /// The order of a map whose type is a sorted one: its comparator.
    #[doc(hidden)]
    fn order(&self) -> Option<Option<Comparator<K>>> {
        None
    }
}

impl<K: Object, V: Object> ToMap<K, V> for Map<K, V> {
    fn to_map(&self) -> Map<K, V> {
        self.clone()
    }
}

impl<K: Object, V: Object> ToMap<K, V> for TreeMap<K, V> {
    fn to_map(&self) -> Map<K, V> {
        self.0.clone()
    }

    fn order(&self) -> Option<Option<Comparator<K>>> {
        Some(self.0.0.order().flatten())
    }
}

impl<K: Object, V: Object> TreeMap<K, V> {
    /// `new TreeMap<>()`: in natural order.
    #[allow(clippy::new_without_default)]
    pub fn new() -> TreeMap<K, V> {
        TreeMap::ordered(None)
    }

    /// `new TreeMap<>(by)`.
    pub fn with_comparator(by: &Comparator<K>) -> TreeMap<K, V> {
        TreeMap::ordered(Some(by.clone()))
    }

    /// `new TreeMap<>(map)`: with the order of `map` when its type is
    /// `TreeMap`, else natural.
    pub fn from(map: &impl ToMap<K, V>) -> TreeMap<K, V> {
        let other = map.to_map();
        let Some(by) = map.order() else {
            let copy = TreeMap::new();
            copy.put_all(&other);
            return copy;
        };
        let tree = Tree::new(by);
        tree.fill_from(&other);
        TreeMap::over(Rc::new(tree))
    }

    fn ordered(by: Option<Comparator<K>>) -> TreeMap<K, V> {
        TreeMap::over(Rc::new(Tree::new(by)))
    }

    pub(super) fn over(ops: Rc<dyn SortedOps<K, V>>) -> TreeMap<K, V> {
        TreeMap(Map(ops.clone()), ops)
    }

    pub(super) fn ops(&self) -> &Rc<dyn SortedOps<K, V>> {
        &self.1
    }

    fn end(&self, side: usize) -> Option<Entry<K, V>> {
        self.1.end_entry(side).map(|pair| Entry::copy_of(&pair))
    }

    fn near(&self, key: &K, side: usize, inclusive: bool) -> Option<Entry<K, V>> {
        let near = self.1.near_entry(key, side, inclusive);
        near.map(|pair| Entry::copy_of(&pair))
    }

    fn near_key(&self, key: &K, side: usize, inclusive: bool) -> Option<K> {
        let near = self.1.near_entry(key, side, inclusive);
        near.map(|pair| pair.key())
    }

    fn part(&self, from: Bound<K>, to: Bound<K>) -> Result<TreeMap<K, V>, Throwable> {
        self.1.clone().part(from, to).map(TreeMap::over)
    }

    /// `map.firstKey()`: `NoSuchElementException` for an empty map.
    pub fn first_key(&self) -> Result<K, Throwable> {
        let first = self.1.end_entry(LEFT).ok_or_else(no_such_element);
        Ok(first?.key())
    }

    /// `map.lastKey()`.
    pub fn last_key(&self) -> Result<K, Throwable> {
        let last = self.1.end_entry(RIGHT).ok_or_else(no_such_element);
        Ok(last?.key())
    }

    /// `map.firstEntry()`: a copy that cannot be changed, as from all the
    /// methods here that give an entry.
    pub fn first_entry(&self) -> Option<Entry<K, V>> {
        self.end(LEFT)
    }

    /// `map.lastEntry()`.
    pub fn last_entry(&self) -> Option<Entry<K, V>> {
        self.end(RIGHT)
    }

    /// `map.pollFirstEntry()`: takes it out.
    pub fn poll_first_entry(&self) -> Option<Entry<K, V>> {
        self.1.poll(LEFT).map(|pair| Entry::copy_of(&pair))
    }

    /// `map.pollLastEntry()`: takes it out.
    pub fn poll_last_entry(&self) -> Option<Entry<K, V>> {
        self.1.poll(RIGHT).map(|pair| Entry::copy_of(&pair))
    }

    /// `map.floorKey(key)`: the last one up to `key`.
    pub fn floor_key(&self, key: &K) -> Option<K> {
        self.near_key(key, LEFT, true)
    }

    /// `map.ceilingKey(key)`: the first one from `key` on.
    pub fn ceiling_key(&self, key: &K) -> Option<K> {
        self.near_key(key, RIGHT, true)
    }

    /// `map.higherKey(key)`: the first one after `key`.
    pub fn higher_key(&self, key: &K) -> Option<K> {
        self.near_key(key, RIGHT, false)
    }

    /// `map.lowerKey(key)`: the last one before `key`.
    pub fn lower_key(&self, key: &K) -> Option<K> {
        self.near_key(key, LEFT, false)
    }

    /// `map.floorEntry(key)`.
    pub fn floor_entry(&self, key: &K) -> Option<Entry<K, V>> {
        self.near(key, LEFT, true)
    }

    /// `map.ceilingEntry(key)`.
    pub fn ceiling_entry(&self, key: &K) -> Option<Entry<K, V>> {
        self.near(key, RIGHT, true)
    }

    /// `map.higherEntry(key)`.
    pub fn higher_entry(&self, key: &K) -> Option<Entry<K, V>> {
        self.near(key, RIGHT, false)
    }

    /// `map.lowerEntry(key)`.
    pub fn lower_entry(&self, key: &K) -> Option<Entry<K, V>> {
        self.near(key, LEFT, false)
    }

    /// `map.descendingMap()`: a view in the other order.
    pub fn descending_map(&self) -> TreeMap<K, V> {
        TreeMap::over(self.1.clone().turned())
    }

    /// `map.navigableKeySet()`: a view.
    pub fn navigable_key_set(&self) -> TreeSet<K> {
        TreeSet::over(Rc::new(SortedKeys::of(self.1.clone())))
    }

    /// `map.descendingKeySet()`: a view.
    pub fn descending_key_set(&self) -> TreeSet<K> {
        self.descending_map().navigable_key_set()
    }

    /// `map.headMap(to)`: a view of the keys before `to`.
    pub fn head_map(&self, to: &K) -> TreeMap<K, V> {
        self.head_map_to(to, false)
    }

    /// `map.headMap(to, inclusive)`. In a map that is a part itself, `to`
    /// must be in it, else it is an `IllegalArgumentException`, thrown.
    pub fn head_map_to(&self, to: &K, inclusive: bool) -> TreeMap<K, V> {
        self.part(None, Some((to.clone(), inclusive))).or_throw()
    }

    /// `map.tailMap(from)`: a view of the keys from `from` on.
    pub fn tail_map(&self, from: &K) -> TreeMap<K, V> {
        self.tail_map_from(from, true)
    }

    /// `map.tailMap(from, inclusive)`.
    pub fn tail_map_from(&self, from: &K, inclusive: bool) -> TreeMap<K, V> {
        self.part(Some((from.clone(), inclusive)), None).or_throw()
    }

    /// `map.subMap(from, to)`: a view of the keys from `from` up to but not
    /// including `to`; `IllegalArgumentException` when `from` is after `to`.
    pub fn sub_map(&self, from: &K, to: &K) -> Result<TreeMap<K, V>, Throwable> {
        self.sub_map_between(from, true, to, false)
    }

    /// `map.subMap(from, fromInclusive, to, toInclusive)`.
    pub fn sub_map_between(
        &self,
        from: &K,
        from_inclusive: bool,
        to: &K,
        to_inclusive: bool,
    ) -> Result<TreeMap<K, V>, Throwable> {
        let from = Some((from.clone(), from_inclusive));
        self.part(from, Some((to.clone(), to_inclusive)))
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

    fn to_v(&self) -> super::V {
        self.0.to_v()
    }

    fn erased(&self) -> Option<Erased> {
        self.0.erased()
    }

    fn narrowed(held: &Erased) -> Option<TreeMap<K, V>> {
        let is_it = held.family() == Family::Map && held.is_sorted();
        is_it.then(|| held.cannot_give("TreeMap"))
    }
}

impl<K: Object, V: Object> fmt::Debug for TreeMap<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
