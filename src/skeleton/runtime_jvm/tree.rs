//! What is under `java.util.TreeMap` and `TreeSet`: the red-black tree of
//! the JDK, which compares the same keys in the same order.
//!
//! Everything is borrowed for a moment only: a comparator or a closure may
//! use the map it was called from.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::collection::Action;
use super::comparator::natural;
use super::entry::{Pair, Slot};
use super::exceptions::{concurrent_modification, illegal_state, no_such_element, null_pointer};
use super::map::{By, Change, Each, Groups, MapOps, Unfilled, View, When, not_null};
use super::object::is_one;
use super::pipeline::{Source, Step};
use super::red_black::{LEFT, NONE, RIGHT, RedBlack};
use super::stream_sources::{Start, key_facts};
use super::{Comparator, Entry, Iterate, Iterator, Map, Object, Throwable, unsupported};

/// The entries of a sorted map, counted from 1.
pub(super) struct Tree<K: Object, V: Object> {
    pairs: RefCell<Vec<Slot<K, V>>>,
    free: RefCell<Vec<u32>>,
    shape: RedBlack,
    root: Cell<u32>,
    size: Cell<usize>,
    /// Counts the entries added and removed, for the iterators. A set of a
    /// sorted one that all comes to an empty `TreeSet` does not count.
    changes: Cell<u32>,
    times_cleared: Cell<u32>,
    /// `None` for the natural order.
    by: Option<Comparator<K>>,
    unfilled: Unfilled,
}

/// Where a key is, or where it belongs: below an entry, on a side.
#[derive(Debug, Clone, Copy)]
enum Place {
    At(u32),
    Below(u32, usize),
}

/// Whether two maps have equal comparators, or none.
fn same_order<K: Object>(a: &Option<Comparator<K>>, b: &Option<Comparator<K>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.equals(b),
        _ => a.is_none() && b.is_none(),
    }
}

impl<K: Object, V: Object> Tree<K, V> {
    pub(super) fn new(by: Option<Comparator<K>>) -> Tree<K, V> {
        Tree {
            pairs: RefCell::default(),
            free: RefCell::default(),
            shape: RedBlack::default(),
            root: Cell::default(),
            size: Cell::default(),
            changes: Cell::default(),
            times_cleared: Cell::default(),
            by,
            unfilled: Unfilled::default(),
        }
    }

    pub(super) fn comparator(&self) -> Option<Comparator<K>> {
        self.by.clone()
    }

    fn root(&self) -> u32 {
        self.unfilled.check();
        self.root.get()
    }

    fn len(&self) -> usize {
        self.unfilled.check();
        self.size.get()
    }

    fn changed(&self) {
        self.unfilled.check();
        self.changes.set(self.changes.get().wrapping_add(1));
    }

    fn check(&self, changes: u32) -> Result<(), Throwable> {
        match self.changes.get() == changes {
            true => Ok(()),
            false => Err(concurrent_modification()),
        }
    }

    pub(super) fn pair(&self, at: u32) -> Option<Rc<Pair<K, V>>> {
        self.pairs.borrow().get(at as usize).cloned().flatten()
    }

    fn entry(&self, at: u32) -> Rc<Pair<K, V>> {
        self.pair(at).expect("an entry in use")
    }

    /// The order of two keys.
    pub(super) fn compare(&self, a: &K, b: &K) -> i32 {
        let tree = || (self.changes.get(), self.root.get());
        let before = tree();
        let order = match &self.by {
            Some(by) => by.compare(a, b),
            None => natural(a, b, "\"k1\""),
        };
        if tree() != before {
            unsupported("a map that is changed while its keys are compared");
        }
        order
    }

    /// Looks for a key as `get` and `put` do.
    fn seek(&self, key: &K) -> Place {
        if self.by.is_none() && key.is_null() {
            null_pointer();
        }
        let mut place = Place::Below(NONE, LEFT);
        let mut at = self.root();
        while at != NONE {
            let side = match self.compare(key, &self.entry(at).key()) {
                0 => return Place::At(at),
                order => usize::from(order > 0),
            };
            place = Place::Below(at, side);
            at = self.shape.child(at, side);
        }
        place
    }

    /// `ceiling`, `higher`, `floor` and `lower`: the entry nearest to a key
    /// on a side of it, or its own when that counts.
    pub(super) fn near(&self, key: &K, side: usize, inclusive: bool) -> u32 {
        let (mut nearest, mut at) = (NONE, self.root());
        while at != NONE {
            let order = self.compare(key, &self.entry(at).key());
            if order == 0 && inclusive {
                return at;
            }
            let key_is_beyond = if side == RIGHT {
                order >= 0
            } else {
                order <= 0
            };
            if !key_is_beyond {
                nearest = at;
            }
            let next = if key_is_beyond { side } else { 1 - side };
            at = self.shape.child(at, next);
        }
        nearest
    }

    /// The first entry or, for the right side, the last.
    pub(super) fn end(&self, side: usize) -> u32 {
        self.shape.end(self.root(), side)
    }

    pub(super) fn changes(&self) -> u32 {
        self.unfilled.check();
        self.changes.get()
    }

    fn new_node(&self, key: K, value: V) -> u32 {
        let pair = Some(Pair::new(key, value));
        let mut pairs = self.pairs.borrow_mut();
        let at = match self.free.borrow_mut().pop() {
            Some(at) => {
                pairs[at as usize] = pair;
                at
            }
            None => {
                if pairs.is_empty() {
                    pairs.push(None);
                }
                pairs.push(pair);
                (pairs.len() - 1) as u32
            }
        };
        self.shape.plant(at);
        at
    }

    /// Adds the first entry. The key is compared with itself, which throws
    /// for one that has no order.
    fn add_first(&self, key: K, value: V) {
        self.compare(&key, &key);
        self.root.set(self.new_node(key, value));
        self.size.set(1);
        self.changed();
    }

    fn add(&self, parent: u32, side: usize, key: K, value: V) {
        if parent == NONE {
            return self.add_first(key, value);
        }
        let new = self.new_node(key, value);
        self.root.set(self.shape.attach(new, parent, side));
        self.size.set(self.size.get() + 1);
        self.changed();
    }

    /// Takes out the entry at `at`. When it has two others below it, the
    /// one after it moves to its place, and an `Entry` shows that one then.
    pub(super) fn delete(&self, at: u32) {
        self.changed();
        self.size.set(self.size.get() - 1);
        let mut gone = at;
        if self.shape.has_two_children(at) {
            gone = self.shape.beside(at, RIGHT);
            self.entry(at).become_copy_of(&self.entry(gone));
        }
        let root = self.root();
        let below = self
            .shape
            .child(gone, LEFT)
            .max(self.shape.child(gone, RIGHT));
        self.shape.detach(gone);
        let root = if gone == root { below } else { root };
        self.root.set(match root {
            NONE => NONE,
            _ => self.shape.root(root),
        });
        let pair = self.pairs.borrow_mut()[gone as usize].take();
        self.free.borrow_mut().push(gone);
        drop(pair);
    }

    /// Fills an empty map with entries that are in its order: the one in the
    /// middle is above the others, and only the lowest level that is not
    /// full is red.
    fn fill(&self, entries: Vec<(K, V)>) {
        let count = entries.len();
        let nodes = entries
            .into_iter()
            .map(|(key, value)| self.new_node(key, value));
        let nodes: Vec<u32> = nodes.collect();
        let full_levels = (count + 1).ilog2();
        self.root.set(self.build(&nodes, full_levels));
        self.size.set(count);
    }

    /// Fills an empty map with as many entries of `other`, which is in its
    /// order, as `other` says that it has.
    pub(super) fn fill_from(&self, other: &Map<K, V>) {
        let size = other.size() as usize;
        let pairs = other.0.clone().walk().into_iter().take(size);
        let entries: Vec<_> = pairs.map(|pair| (pair.key(), pair.value())).collect();
        if !entries.is_empty() {
            self.fill(entries);
        }
    }

    /// Takes the entries of `other`, which has the same comparator, each in
    /// its place. `value` gives the new values in the order of the keys.
    fn take_all_of<W: Object>(
        &self,
        other: &Tree<K, W>,
        value: &mut dyn FnMut(W) -> Result<V, Throwable>,
    ) -> Step {
        let mut pairs = vec![None; other.pairs.borrow().len()];
        let mut at = other.end(LEFT);
        while at != NONE {
            let pair = other.entry(at);
            pairs[at as usize] = Some(Pair::new(pair.key(), value(pair.value())?));
            at = other.shape.beside(at, RIGHT);
        }
        self.unfilled.end();
        self.changed();
        self.pairs.replace(pairs);
        // What was removed from this one left places that are taken now.
        self.free.take();
        self.shape.become_that_of(&other.shape);
        self.root.set(other.root.get());
        self.size.set(other.size.get());
        Ok(())
    }

    fn build(&self, nodes: &[u32], full_levels: u32) -> u32 {
        if nodes.is_empty() {
            return NONE;
        }
        let middle = (nodes.len() - 1) / 2;
        let levels = full_levels.wrapping_sub(1);
        let left = self.build(&nodes[..middle], levels);
        let right = self.build(&nodes[middle + 1..], levels);
        self.shape
            .join(nodes[middle], [left, right], full_levels == 0);
        nodes[middle]
    }

    /// The source of a stream along the tree to a side of it.
    pub(super) fn source_of(tree: Rc<Tree<K, V>>, side: usize) -> Box<dyn Source<Rc<Pair<K, V>>>> {
        Box::new(Streamed {
            tree,
            side,
            left: None,
        })
    }

    /// The iterator from the entry `first` to before the key `end`.
    pub(super) fn iterator(
        self: &Rc<Self>,
        first: u32,
        end: Option<K>,
        side: usize,
    ) -> Iterator<Rc<Pair<K, V>>> {
        Iterator::new(Cursor {
            tree: self.clone(),
            next: RefCell::new(self.pair(first).map(|pair| (first, pair))),
            last: Cell::new(NONE),
            changes: Cell::new(self.changes.get()),
            end,
            side,
        })
    }
}

/// A stream along the tree.
struct Streamed<K: Object, V: Object> {
    tree: Rc<Tree<K, V>>,
    side: usize,
    /// The next entry, and the size and the changes of the tree when it was
    /// looked at first.
    left: Option<(u32, usize, u32)>,
}

impl<K: Object, V: Object> Streamed<K, V> {
    fn left(&mut self) -> (u32, usize, u32) {
        let Streamed { tree, side, left } = self;
        *left.get_or_insert_with(|| (tree.end(1 - *side), tree.size.get(), tree.changes.get()))
    }

    /// The JDK goes on from an entry, wherever it is now.
    fn stop_when_changed(&self, changes: u32) {
        if self.tree.changes.get() != changes {
            unsupported("a TreeMap or TreeSet that is changed while a stream goes through it");
        }
    }
}

impl<K: Object, V: Object> Source<Rc<Pair<K, V>>> for Streamed<K, V> {
    fn size(&mut self) -> Option<i64> {
        Some(self.left().1 as i64)
    }

    fn all(&mut self, to: &mut Action<'_, Rc<Pair<K, V>>>) -> Step {
        let (mut at, size, changes) = self.left();
        self.left = Some((NONE, size, changes));
        while at != NONE {
            self.stop_when_changed(changes);
            to(self.tree.entry(at))?;
            self.stop_when_changed(changes);
            at = self.tree.shape.beside(at, self.side);
        }
        Ok(())
    }

    fn one(&mut self, to: &mut Action<'_, Rc<Pair<K, V>>>) -> Result<bool, Throwable> {
        let (at, size, changes) = self.left();
        if at == NONE {
            return Ok(false);
        }
        self.stop_when_changed(changes);
        let next = self.tree.shape.beside(at, self.side);
        self.left = Some((next, size, changes));
        to(self.tree.entry(at))?;
        self.tree.check(changes)?;
        Ok(true)
    }
}

impl<K: Object, V: Object> MapOps<K, V> for Tree<K, V> {
    fn class_name(&self) -> &'static str {
        "java.util.TreeMap"
    }

    fn view_class(&self, view: View) -> &'static str {
        match view {
            View::Keys => "java.util.TreeMap$KeySet",
            View::Values => "java.util.TreeMap$Values",
            View::Entries => "java.util.TreeMap$EntrySet",
        }
    }

    fn size(&self) -> i32 {
        self.len() as i32
    }

    fn find(&self, key: &K) -> Option<Rc<Pair<K, V>>> {
        match self.seek(key) {
            Place::At(at) => self.pair(at),
            Place::Below(..) => None,
        }
    }

    fn walk(self: Rc<Self>) -> Iterator<Rc<Pair<K, V>>> {
        self.iterator(self.end(LEFT), None, RIGHT)
    }

    fn source(self: Rc<Self>, _view: View) -> Start<Rc<Pair<K, V>>> {
        let facts = key_facts(&*self);
        (Tree::source_of(self, RIGHT), facts)
    }

    fn put(&self, key: K, value: V) -> Option<V> {
        if self.root() == NONE {
            self.add_first(key, value);
            return None;
        }
        match self.seek(&key) {
            Place::At(at) => Some(self.entry(at).set_value(value)),
            Place::Below(parent, side) => {
                self.add(parent, side, key, value);
                None
            }
        }
    }

    fn put_if_absent(&self, key: K, value: V) -> Option<V> {
        if self.root() == NONE {
            return self.put(key, value);
        }
        match self.seek(&key) {
            Place::At(at) => {
                let pair = self.entry(at);
                let old = pair.value();
                if old.is_null() {
                    pair.set_value(value);
                }
                Some(old)
            }
            Place::Below(parent, side) => {
                self.add(parent, side, key, value);
                None
            }
        }
    }

    fn put_all(&self, other: &Map<K, V>) {
        let is_sorted = |order| self.size.get() == 0 && same_order(&self.by, &order);
        if other.size() > 0 && other.0.order().is_some_and(is_sorted) {
            self.changed();
            return self.fill_from(other);
        }
        self.put_each(other);
    }

    fn replace(&self, key: K, value: V) -> Option<V> {
        self.find(&key).map(|pair| pair.set_value(value))
    }

    fn remove(&self, key: &K) -> Option<V> {
        let Place::At(at) = self.seek(key) else {
            return None;
        };
        let value = self.entry(at).value();
        self.delete(at);
        Some(value)
    }

    /// It never looks for changes: the JDK goes on from an entry, wherever it
    /// is now.
    fn contains_value(self: Rc<Self>, value: &V) -> bool {
        let mut at = self.end(LEFT);
        while at != NONE {
            let (pair, cleared) = (self.entry(at), self.times_cleared.get());
            if value.equals(&pair.value()) {
                return true;
            }
            if self.times_cleared.get() != cleared {
                unsupported("an equals that clears the TreeMap which asks it");
            }
            // From one that was taken out there is no way on.
            let is_there = self.pair(at).is_some_and(|now| Rc::ptr_eq(&now, &pair));
            at = match is_there {
                true => self.shape.beside(at, RIGHT),
                false => NONE,
            };
        }
        false
    }

    /// The value in the map is asked, as for an entry.
    fn remove_value(self: Rc<Self>, value: &V) -> bool {
        self.remove_first(&|there| there.equals(value))
    }

    fn remove_entry(&self, entry: &Entry<K, V>) -> bool {
        let Place::At(at) = self.seek(&entry.get_key()) else {
            return false;
        };
        let changes = self.changes.get();
        let is = self.entry(at).value().equals(&entry.get_value());
        if is {
            if self.changes.get() != changes {
                unsupported("an equals that changes the map which asks it");
            }
            self.delete(at);
        }
        is
    }

    fn alter(
        &self,
        key: K,
        when: When,
        change: &mut Change<'_, V>,
    ) -> Result<Option<V>, Throwable> {
        let place = match self.root() {
            NONE if when != When::Present => Place::Below(NONE, LEFT),
            _ => self.seek(&key),
        };
        let old = match place {
            Place::At(at) => not_null(Some(self.entry(at).value())),
            Place::Below(..) => None,
        };
        match (when, &old) {
            (When::Absent, Some(_)) => return Ok(old),
            (When::Present, None) => return Ok(None),
            _ => {}
        }
        let changes = self.changes.get();
        let new = not_null(change(old)?);
        self.check(changes)?;
        match (place, &new) {
            (Place::At(at), Some(value)) => {
                self.entry(at).set_value(value.clone());
            }
            (Place::At(at), None) if when != When::Absent => self.delete(at),
            (Place::Below(parent, side), Some(value)) => self.add(parent, side, key, value.clone()),
            _ => {}
        }
        Ok(new)
    }

    fn clear(self: Rc<Self>) {
        self.changed();
        self.times_cleared
            .set(self.times_cleared.get().wrapping_add(1));
        self.size.set(0);
        self.root.set(NONE);
        self.free.take();
        drop(self.pairs.take());
    }

    /// Unlike that of the views it looks for changes after every step.
    fn for_each(self: Rc<Self>, action: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        let changes = self.changes.get();
        let mut at = self.end(LEFT);
        while at != NONE {
            action(self.entry(at))?;
            self.check(changes)?;
            at = self.shape.beside(at, RIGHT);
        }
        Ok(())
    }

    fn order(&self) -> Option<Option<Comparator<K>>> {
        Some(self.by.clone())
    }

    fn groups(self: Rc<Self>) -> Option<Groups<K, V>> {
        let tree = Rc::new(Tree::new(self.comparator()));
        self.unfilled.start("a groupingBy");
        Some(Groups {
            numbers: Map(tree.clone()),
            fill: Box::new(move |_, value| self.take_all_of(&tree, value)),
        })
    }

    fn wait(&self, waits: bool) {
        self.unfilled.wait(waits);
    }

    /// Two keys that the order takes for one show it: the first stays.
    fn put_in_any_order(&self, entries: Vec<(K, V)>, _by: By) -> bool {
        let there: Vec<bool> = self.pairs.borrow().iter().map(Option::is_some).collect();
        let mut shows = false;
        for (key, value) in entries {
            match self.root() {
                NONE => self.add_first(key, value),
                _ => match self.seek(&key) {
                    Place::At(at) => {
                        let pair = self.entry(at);
                        let was_there = there.get(at as usize) == Some(&true);
                        shows |= !was_there && !is_one(&key, &pair.key());
                        pair.set_value(value);
                    }
                    Place::Below(parent, side) => self.add(parent, side, key, value),
                },
            }
        }
        !shows
    }

    fn fill_sorted(
        &self,
        order: &Option<Comparator<K>>,
        entries: &dyn Fn() -> Vec<(K, V)>,
    ) -> bool {
        if self.len() > 0 || !same_order(&self.by, order) {
            return false;
        }
        let entries = entries();
        if !entries.is_empty() {
            self.fill(entries);
        }
        true
    }
}

/// Where an iterator goes next, and the entry that is there now.
type Next<K, V> = Option<(u32, Rc<Pair<K, V>>)>;

/// The iterator over a tree or a part of it.
struct Cursor<K: Object, V: Object> {
    tree: Rc<Tree<K, V>>,
    next: RefCell<Next<K, V>>,
    last: Cell<u32>,
    changes: Cell<u32>,
    /// The key it stops before.
    end: Option<K>,
    /// To which side it goes.
    side: usize,
}

impl<K: Object, V: Object> Cursor<K, V> {
    fn upcoming(&self) -> Next<K, V> {
        let next = self.next.borrow().clone();
        let is_end = |key: K| self.end.as_ref().is_some_and(|end| end.same(&key));
        next.filter(|(_, pair)| !is_end(pair.key()))
    }

    fn go_to(&self, at: u32) {
        self.next.replace(self.tree.pair(at).map(|pair| (at, pair)));
    }
}

impl<K: Object, V: Object> Iterate<Rc<Pair<K, V>>> for Cursor<K, V> {
    fn has_next(&self) -> bool {
        self.upcoming().is_some()
    }

    fn next(&self) -> Result<Rc<Pair<K, V>>, Throwable> {
        let (at, pair) = self.upcoming().ok_or_else(no_such_element)?;
        self.tree.check(self.changes.get())?;
        self.last.set(at);
        self.go_to(self.tree.shape.beside(at, self.side));
        Ok(pair)
    }

    fn remove(&self) -> Result<(), Throwable> {
        let last = self.last.get();
        if last == NONE {
            return Err(illegal_state());
        }
        self.tree.check(self.changes.get())?;
        // The entry after it moves to its place.
        let moves = self.side == RIGHT && self.tree.shape.has_two_children(last);
        self.tree.delete(last);
        if moves {
            self.go_to(last);
        }
        self.last.set(NONE);
        self.changes.set(self.tree.changes.get());
        Ok(())
    }
}
