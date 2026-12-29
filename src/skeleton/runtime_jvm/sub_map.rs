//! The views of a `TreeMap`: `headMap`, `tailMap`, `subMap` and
//! `descendingMap`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::entry::Pair;
use super::exceptions::{illegal_argument, null_pointer};
use super::map::{Change, MapOps, View, When};
use super::red_black::{LEFT, NONE, RIGHT};
use super::stream_sources::{self, OfIterator, Start, key_facts};
use super::tree::Tree;
use super::{Comparator, Entry, Iterator, Object, OrThrow, Throwable, throw};

/// A key where a part of a map begins or ends, and whether it is in it.
pub(super) type Bound<K> = Option<(K, bool)>;

/// What a sorted map can do besides what every map can.
pub(super) trait SortedOps<K: Object, V: Object>: MapOps<K, V> {
    /// The first entry or, for the right side, the last.
    fn end_entry(&self, side: usize) -> Option<Rc<Pair<K, V>>>;

    /// The entry nearest to a key: `ceiling` and `higher` for the right
    /// side, `floor` and `lower` for the left.
    fn near_entry(&self, key: &K, side: usize, inclusive: bool) -> Option<Rc<Pair<K, V>>>;

    /// `pollFirstEntry` and `pollLastEntry`.
    fn poll(&self, side: usize) -> Option<Rc<Pair<K, V>>>;

    /// `subMap`, `headMap` and `tailMap`.
    fn part(
        self: Rc<Self>,
        from: Bound<K>,
        to: Bound<K>,
    ) -> Result<Rc<dyn SortedOps<K, V>>, Throwable>;

    /// `descendingMap`.
    fn turned(self: Rc<Self>) -> Rc<dyn SortedOps<K, V>>;
}

fn copy<K: Object, V: Object>(pair: &Pair<K, V>) -> Rc<Pair<K, V>> {
    Pair::new(pair.key(), pair.value())
}

impl<K: Object, V: Object> SortedOps<K, V> for Tree<K, V> {
    fn end_entry(&self, side: usize) -> Option<Rc<Pair<K, V>>> {
        self.pair(self.end(side))
    }

    fn near_entry(&self, key: &K, side: usize, inclusive: bool) -> Option<Rc<Pair<K, V>>> {
        self.pair(self.near(key, side, inclusive))
    }

    fn poll(&self, side: usize) -> Option<Rc<Pair<K, V>>> {
        let at = self.end(side);
        let polled = copy(&*self.pair(at)?);
        self.delete(at);
        Some(polled)
    }

    fn part(
        self: Rc<Self>,
        from: Bound<K>,
        to: Bound<K>,
    ) -> Result<Rc<dyn SortedOps<K, V>>, Throwable> {
        Ok(Rc::new(SubMap::new(self, from, to, false)?))
    }

    fn turned(self: Rc<Self>) -> Rc<dyn SortedOps<K, V>> {
        Rc::new(SubMap {
            tree: self,
            low: None,
            high: None,
            descending: true,
            counted: Cell::default(),
            turned: RefCell::default(),
        })
    }
}

/// The entries between two keys, in the order of the tree or the other way
/// round.
struct SubMap<K: Object, V: Object> {
    tree: Rc<Tree<K, V>>,
    low: Bound<K>,
    high: Bound<K>,
    descending: bool,
    /// The size, and the state of the tree it is of. The JDK too counts only
    /// after a change.
    counted: Cell<(Option<u32>, i32)>,
    turned: RefCell<Option<Rc<SubMap<K, V>>>>,
}

impl<K: Object, V: Object> SubMap<K, V> {
    fn new(
        tree: Rc<Tree<K, V>>,
        low: Bound<K>,
        high: Bound<K>,
        descending: bool,
    ) -> Result<SubMap<K, V>, Throwable> {
        match (&low, &high) {
            (Some((low, _)), Some((high, _))) => {
                if tree.compare(low, high) > 0 {
                    return Err(illegal_argument("fromKey > toKey"));
                }
            }
            (Some((key, _)), None) | (None, Some((key, _))) => {
                // Throws for a key that has no order.
                tree.compare(key, key);
            }
            (None, None) => {}
        }
        Ok(SubMap {
            tree,
            low,
            high,
            descending,
            counted: Cell::default(),
            turned: RefCell::default(),
        })
    }

    /// The side of the tree that is this side of the view.
    fn in_tree(&self, side: usize) -> usize {
        if self.descending { 1 - side } else { side }
    }

    /// Whether a key is past the end of the view on a side of the tree. On
    /// the very end it is not when `on_end` is.
    fn is_past(&self, key: &K, side: usize, on_end: bool) -> bool {
        let bound = if side == LEFT { &self.low } else { &self.high };
        let Some((end, inclusive)) = bound else {
            return false;
        };
        let order = match side {
            LEFT => self.tree.compare(key, end),
            _ if on_end => self.tree.compare(end, key),
            _ => -self.tree.compare(key, end).signum(),
        };
        order < 0 || order == 0 && !inclusive && !on_end
    }

    fn has(&self, key: &K) -> bool {
        !self.is_past(key, LEFT, false) && !self.is_past(key, RIGHT, false)
    }

    /// Whether a part of the view may begin or end at `key`.
    fn may_end(&self, bound: &Bound<K>) -> bool {
        match bound {
            None => true,
            Some((key, true)) => self.has(key),
            Some((key, false)) => !self.is_past(key, LEFT, true) && !self.is_past(key, RIGHT, true),
        }
    }

    fn iterator(&self) -> Iterator<Rc<Pair<K, V>>> {
        let side = self.in_tree(RIGHT);
        let first = self.end(1 - side);
        let bound = if side == LEFT { &self.low } else { &self.high };
        // The first key past the end.
        let end = bound.as_ref().and_then(|(key, inclusive)| {
            let past = self.tree.near(key, side, !inclusive);
            self.tree.pair(past).map(|pair| pair.key())
        });
        self.tree.iterator(first, end, side)
    }

    /// The first or last entry of the view on a side of the tree.
    fn end(&self, side: usize) -> u32 {
        let bound = if side == LEFT { &self.low } else { &self.high };
        let at = match bound {
            None => self.tree.end(side),
            Some((key, inclusive)) => self.tree.near(key, 1 - side, *inclusive),
        };
        self.unless_past(at, 1 - side)
    }

    fn unless_past(&self, at: u32, side: usize) -> u32 {
        match self.tree.pair(at) {
            Some(pair) if !self.is_past(&pair.key(), side, false) => at,
            _ => NONE,
        }
    }

    fn check(&self, key: &K) {
        if !self.has(key) {
            throw(illegal_argument("key out of range"));
        }
    }
}

impl<K: Object, V: Object> MapOps<K, V> for SubMap<K, V> {
    fn class_name(&self) -> &'static str {
        match self.descending {
            false => "java.util.TreeMap$AscendingSubMap",
            true => "java.util.TreeMap$DescendingSubMap",
        }
    }

    fn view_class(&self, view: View) -> &'static str {
        match (view, self.descending) {
            (View::Keys, _) => "java.util.TreeMap$KeySet",
            (View::Values, _) => "java.util.AbstractMap$2",
            (_, false) => "java.util.TreeMap$AscendingSubMap$AscendingEntrySetView",
            (_, true) => "java.util.TreeMap$DescendingSubMap$DescendingEntrySetView",
        }
    }

    fn size(&self) -> i32 {
        if self.low.is_none() && self.high.is_none() {
            return self.tree.size();
        }
        let changes = Some(self.tree.changes());
        let (counted, size) = self.counted.get();
        if counted == changes {
            return size;
        }
        self.counted.set((changes, 0));
        for (i, _) in self.iterator().into_iter().enumerate() {
            self.counted.set((changes, i as i32 + 1));
        }
        self.counted.get().1
    }

    fn is_empty(&self) -> bool {
        if self.low.is_none() && self.high.is_none() {
            return self.tree.is_empty();
        }
        let first = self.tree.pair(self.end(LEFT));
        first.is_none_or(|pair| self.is_past(&pair.key(), RIGHT, false))
    }

    fn find(&self, key: &K) -> Option<Rc<Pair<K, V>>> {
        if self.has(key) {
            self.tree.find(key)
        } else {
            None
        }
    }

    fn walk(self: Rc<Self>) -> Iterator<Rc<Pair<K, V>>> {
        self.iterator()
    }

    fn source(self: Rc<Self>, view: View) -> Start<Rc<Pair<K, V>>> {
        let facts = key_facts(&*self);
        match view {
            View::Keys if self.descending && self.low.is_none() && self.high.is_none() => {
                (Tree::source_of(self.tree.clone(), LEFT), facts)
            }
            View::Keys => (Box::new(OfIterator(self.iterator())), facts),
            _ => stream_sources::of_map(self),
        }
    }

    fn remove_key(&self, key: &K) -> bool {
        let size = self.size();
        self.remove(key);
        self.size() != size
    }

    fn remove_entry(&self, entry: &Entry<K, V>) -> bool {
        self.has(&entry.get_key()) && self.tree.remove_entry(entry)
    }

    fn put(&self, key: K, value: V) -> Option<V> {
        self.check(&key);
        self.tree.put(key, value)
    }

    fn remove(&self, key: &K) -> Option<V> {
        if self.has(key) {
            self.tree.remove(key)
        } else {
            None
        }
    }

    fn put_if_absent(&self, key: K, value: V) -> Option<V> {
        self.check(&key);
        self.tree.put_if_absent(key, value)
    }

    fn refuse_null(&self, key: &K) -> ! {
        self.check(key);
        null_pointer()
    }

    fn alter(
        &self,
        key: K,
        when: When,
        change: &mut Change<'_, V>,
    ) -> Result<Option<V>, Throwable> {
        if self.has(&key) {
            return self.tree.alter(key, when, change);
        }
        if when != When::Present && change(None)?.is_some() {
            return Err(illegal_argument("key out of range"));
        }
        Ok(None)
    }

    fn order(&self) -> Option<Option<Comparator<K>>> {
        let by = self.tree.comparator();
        Some(match self.descending {
            false => by,
            true => Some(by.map_or_else(Comparator::reverse_order, |by| by.reversed())),
        })
    }
}

impl<K: Object, V: Object> SortedOps<K, V> for SubMap<K, V> {
    fn end_entry(&self, side: usize) -> Option<Rc<Pair<K, V>>> {
        self.tree.pair(self.end(self.in_tree(side)))
    }

    fn near_entry(&self, key: &K, side: usize, inclusive: bool) -> Option<Rc<Pair<K, V>>> {
        let side = self.in_tree(side);
        let at = match self.is_past(key, 1 - side, false) {
            true => self.end(1 - side),
            false => self.unless_past(self.tree.near(key, side, inclusive), side),
        };
        self.tree.pair(at)
    }

    fn poll(&self, side: usize) -> Option<Rc<Pair<K, V>>> {
        let at = self.end(self.in_tree(side));
        let polled = copy(&*self.tree.pair(at)?);
        self.tree.delete(at);
        Some(polled)
    }

    fn part(
        self: Rc<Self>,
        from: Bound<K>,
        to: Bound<K>,
    ) -> Result<Rc<dyn SortedOps<K, V>>, Throwable> {
        if !self.may_end(&from) {
            return Err(illegal_argument("fromKey out of range"));
        }
        if !self.may_end(&to) {
            return Err(illegal_argument("toKey out of range"));
        }
        let (low, high) = if self.descending {
            (to, from)
        } else {
            (from, to)
        };
        let part = SubMap::new(
            self.tree.clone(),
            low.or_else(|| self.low.clone()),
            high.or_else(|| self.high.clone()),
            self.descending,
        )?;
        Ok(Rc::new(part))
    }

    fn turned(self: Rc<Self>) -> Rc<dyn SortedOps<K, V>> {
        if let Some(turned) = self.turned.borrow().clone() {
            return turned;
        }
        let (low, high) = (self.low.clone(), self.high.clone());
        let turned = SubMap::new(self.tree.clone(), low, high, !self.descending);
        let turned = Rc::new(turned.or_throw());
        self.turned.replace(Some(turned.clone()));
        turned
    }
}
