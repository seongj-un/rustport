//! What `TreeSet` and the key set of a `TreeMap` do besides what every set
//! can: they are the keys of a sorted map.

use std::rc::Rc;

use super::collection::CollectionOps;
use super::sub_map::{Bound, SortedOps};
use super::{Object, Set, Throwable, views};

pub(super) trait SortedSetOps<T: Object> {
    /// The set with the methods that all have.
    fn set(&self) -> Set<T>;

    /// The first element or, for the right side, the last.
    fn end(&self, side: usize) -> Option<T>;

    /// `ceiling` and `higher` for the right side, `floor` and `lower` for
    /// the left.
    fn near(&self, x: &T, side: usize, inclusive: bool) -> Option<T>;

    fn poll(&self, side: usize) -> Option<T>;

    fn part(&self, from: Bound<T>, to: Bound<T>) -> Result<Rc<dyn SortedSetOps<T>>, Throwable>;

    /// `descendingSet`.
    fn turned(&self) -> Rc<dyn SortedSetOps<T>>;
}

type ToSet<K, V> = fn(Rc<dyn SortedOps<K, V>>) -> Rc<dyn CollectionOps<K>>;

/// The keys of a map as a sorted set, which `set` makes a set.
pub(super) struct SortedKeys<K: Object, V: Object> {
    map: Rc<dyn SortedOps<K, V>>,
    set: ToSet<K, V>,
}

impl<K: Object, V: Object> SortedKeys<K, V> {
    pub(super) fn new(map: Rc<dyn SortedOps<K, V>>, set: ToSet<K, V>) -> SortedKeys<K, V> {
        SortedKeys { map, set }
    }

    /// `navigableKeySet()`.
    pub(super) fn of(map: Rc<dyn SortedOps<K, V>>) -> SortedKeys<K, V> {
        SortedKeys::new(map, |map| views::keys(map))
    }

    fn like(&self, map: Rc<dyn SortedOps<K, V>>) -> Rc<dyn SortedSetOps<K>> {
        Rc::new(SortedKeys::new(map, self.set))
    }
}

impl<K: Object, V: Object> SortedSetOps<K> for SortedKeys<K, V> {
    fn set(&self) -> Set<K> {
        Set((self.set)(self.map.clone()))
    }

    fn end(&self, side: usize) -> Option<K> {
        self.map.end_entry(side).map(|pair| pair.key())
    }

    fn near(&self, x: &K, side: usize, inclusive: bool) -> Option<K> {
        let near = self.map.near_entry(x, side, inclusive);
        near.map(|pair| pair.key())
    }

    fn poll(&self, side: usize) -> Option<K> {
        self.map.poll(side).map(|pair| pair.key())
    }

    fn part(&self, from: Bound<K>, to: Bound<K>) -> Result<Rc<dyn SortedSetOps<K>>, Throwable> {
        Ok(self.like(self.map.clone().part(from, to)?))
    }

    fn turned(&self) -> Rc<dyn SortedSetOps<K>> {
        self.like(self.map.clone().turned())
    }
}
