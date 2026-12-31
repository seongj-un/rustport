//! What is under `java.util.HashMap`, `LinkedHashMap` and their sets: a
//! table that puts its entries where the JDK does, so that a walk over it
//! meets them in the same order.
//!
//! The order a Java program sees is the order of the bins, and in a bin the
//! order of its list. That depends on the whole history of the map: its
//! first size, when it grew, which entries were removed, and for a bin with
//! many entries on the shape of a tree (`hash_trees.rs`).
//!
//! Everything is borrowed for a moment only: a key's `equals` or a closure
//! may use the map it was called from.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::collection::Action;
use super::collector::stop_for_order;
use super::entry::Pair;
use super::exceptions::{concurrent_modification, illegal_state, no_such_element};
use super::hash_trees::{LIST_MAX, Trees};
use super::map::{Came, Unfilled};
use super::object::same_or_equal;
use super::pipeline::{NoOrder, Source, Varied};
use super::red_black::NONE;
use super::{Iterate, JString, Object, Throwable, float, hash, unsupported};

/// Bins a table has at first, and the entries it takes before it grows.
const FIRST_SIZE: usize = 16;
const FIRST_LIMIT: i32 = 12;

const MAX_SIZE: usize = 1 << 30;

struct Node<K, V> {
    /// The key's hash code with its upper half mixed into the lower.
    hash: i32,
    /// The next entry of the bin.
    next: u32,
    pair: Rc<Pair<K, V>>,
}

/// In which order a table is walked over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    /// That of the bins: a `HashMap`.
    Bins,
    /// The order in which the entries came: a `LinkedHashMap`.
    Came,
    /// The order in which they were last used.
    Used,
}

/// The entries of a map, counted from 1.
pub(super) struct HashTable<K, V> {
    /// All entries by their number; a removed one leaves its place free.
    nodes: RefCell<Vec<Option<Node<K, V>>>>,
    free: RefCell<Vec<u32>>,
    /// The first entry of each bin. Empty before the first entry comes.
    bins: RefCell<Vec<u32>>,
    pub(super) trees: Trees,
    pub(super) order: Order,
    /// For an order that is not that of the bins: the entries before and
    /// after each one, and the first and the last.
    links: RefCell<Vec<[u32; 2]>>,
    ends: Cell<[u32; 2]>,
    size: Cell<usize>,
    /// With more entries than this the table grows. Before there are bins it
    /// is how many there will be, or 0.
    limit: Cell<i32>,
    load_factor: f32,
    /// Counts the entries added and removed, for the iterators.
    changes: Cell<u32>,
    /// Whether the JDK's order of the bins changes from run to run.
    pub(super) order_varies: Cell<bool>,
    /// How many `forEach` are at work, and the entries removed meanwhile:
    /// the JDK's go on from such an entry.
    at_work: Cell<u32>,
    gone: RefCell<Vec<u32>>,
    times_grown: Cell<u32>,
    unfilled: Unfilled,
}

/// The next power of two, at least 1.
fn table_size(capacity: i32) -> i32 {
    (capacity.max(1) as usize).next_power_of_two().min(MAX_SIZE) as i32
}

/// The hash code of a key as a table uses it, and whether it changes from
/// run to run.
pub(super) fn spread(key: &impl Object) -> (i32, bool) {
    let (hash, varies) = hash::of_key(key);
    (hash ^ super::ushr(hash, 16), varies)
}

impl<K: Object, V: Object> HashTable<K, V> {
    pub(super) fn new(order: Order) -> HashTable<K, V> {
        HashTable {
            nodes: RefCell::default(),
            free: RefCell::default(),
            bins: RefCell::default(),
            trees: Trees::default(),
            order,
            links: RefCell::default(),
            ends: Cell::default(),
            size: Cell::default(),
            limit: Cell::default(),
            load_factor: 0.75,
            changes: Cell::default(),
            order_varies: Cell::default(),
            at_work: Cell::default(),
            gone: RefCell::default(),
            times_grown: Cell::default(),
            unfilled: Unfilled::default(),
        }
    }

    /// `new HashMap<>(capacity, loadFactor)`.
    pub(super) fn with_load_factor(
        order: Order,
        capacity: i32,
        load_factor: f32,
    ) -> Result<HashTable<K, V>, Throwable> {
        let illegal = |what: &str, value: JString| {
            let message = JString::new("Illegal ").concat(what).concat(": ");
            Throwable::new("java.lang.IllegalArgumentException", message.concat(value))
        };
        if capacity < 0 {
            return Err(illegal("initial capacity", capacity.to_string().into()));
        }
        if load_factor.is_nan() || load_factor <= 0.0 {
            return Err(illegal("load factor", float::to_string(load_factor)));
        }
        Ok(HashTable {
            limit: Cell::new(table_size(capacity)),
            load_factor,
            ..HashTable::new(order)
        })
    }

    /// The empty table that `new HashSet<>(collection)` adds its `count`
    /// elements to.
    pub(super) fn for_elements(order: Order, count: i32) -> HashTable<K, V> {
        let table = HashTable::new(order);
        table.reserve(count.max(FIRST_LIMIT));
        table
    }

    /// Makes room as `putAll(map)` and `new HashMap<>(map)` do before they
    /// put the `count` entries of `map`.
    pub(super) fn reserve(&self, count: i32) {
        if count <= 0 {
            return;
        }
        if self.bins() == 0 {
            let capacity = (f64::from(count) / f64::from(self.load_factor)).ceil() as i32;
            if capacity > self.limit.get() {
                self.limit.set(table_size(capacity));
            }
        } else {
            while count > self.limit.get() && self.bins() < MAX_SIZE {
                self.grow();
            }
        }
    }

    /// An empty table that puts its entries where this one would.
    pub(super) fn like<W: Object>(&self) -> HashTable<K, W> {
        HashTable {
            bins: RefCell::new(vec![NONE; self.bins()]),
            limit: self.limit.clone(),
            load_factor: self.load_factor,
            ..HashTable::new(self.order)
        }
    }

    /// An empty table that puts its entries where this one would, which
    /// waits for them.
    pub(super) fn start_filling<W: Object>(&self) -> HashTable<K, W> {
        if self.at_work.get() > 0 {
            unsupported("a groupingBy into a map that a forEach goes over");
        }
        let like = self.like();
        self.unfilled.start("a groupingBy");
        like
    }

    pub(super) fn wait_for_entries(&self, waits: bool) {
        self.unfilled.wait(waits);
    }

    /// Takes the entries of `other`, which came from
    /// [`HashTable::start_filling`], each in its place. `value` gives the new
    /// values in the order of a walk.
    pub(super) fn take_all_of<W: Object>(
        &self,
        other: &HashTable<K, W>,
        came: Came,
        value: &mut dyn FnMut(W) -> Result<V, Throwable>,
    ) -> Result<(), Throwable> {
        if self.order != Order::Bins && other.len() > 1 && came != Came::InOrder {
            stop_for_order();
        }
        let all: Vec<u32> = match self.order {
            Order::Bins => {
                let bins = other.bins.borrow().clone().into_iter();
                bins.flat_map(|first| other.list(first)).collect()
            }
            _ => other.in_order(),
        };
        let mut nodes = Vec::new();
        nodes.resize_with(other.nodes.borrow().len(), || None);
        for &at in &all {
            nodes[at as usize] = Some(Node {
                hash: other.hash_at(at),
                next: other.next(at),
                pair: Pair::new(other.key(at), value(other.value(at))?),
            });
        }
        self.unfilled.end();
        let shows_the_last =
            came == Came::InAnyOrder { again: true } && self.may_be_smaller_with(all.len());
        self.changed();
        self.nodes.replace(nodes);
        // What was removed from this one left places that are taken now.
        self.free.take();
        self.bins.replace(other.bins.take());
        self.trees.become_those_of(&other.trees);
        self.links.replace(other.links.take());
        self.ends.set(other.ends.get());
        self.size.set(other.len());
        self.limit.set(other.limit.get());
        self.order_varies.set(other.order_varies.get());
        if came != Came::InOrder {
            self.came_in_any_order(&all);
        }
        if shows_the_last {
            self.order_varies.set(true);
        }
        Ok(())
    }

    /// Whether the size that this empty table gets with `count` entries of
    /// `computeIfAbsent` depends on when the last new one comes: the table
    /// does not grow for that one, but for any call after it.
    fn may_be_smaller_with(&self, count: usize) -> bool {
        let table = self.like::<()>();
        table.make_room();
        while count as i64 > i64::from(table.limit.get()) + 1 {
            let limit = table.limit.get();
            table.grow();
            if table.limit.get() <= limit {
                // It grows for one call after the other.
                return true;
            }
        }
        count as i64 > i64::from(table.limit.get())
    }

    /// The entries in the order in which they came or were used.
    fn in_order(&self) -> Vec<u32> {
        let links = self.links.borrow();
        let next = |at: &u32| Some(links[*at as usize][1]).filter(|at| *at != NONE);
        let first = Some(self.ends.get()[0]).filter(|at| *at != NONE);
        std::iter::successors(first, next).collect()
    }

    pub(super) fn len(&self) -> usize {
        self.unfilled.check();
        self.size.get()
    }

    pub(super) fn changes(&self) -> u32 {
        self.unfilled.check();
        self.changes.get()
    }

    fn changed(&self) {
        self.unfilled.check();
        self.changes.set(self.changes.get().wrapping_add(1));
    }

    // -------------------------------------------------------- entries

    fn node<R>(&self, at: u32, look: impl FnOnce(&mut Node<K, V>) -> R) -> R {
        let mut nodes = self.nodes.borrow_mut();
        look(nodes[at as usize].as_mut().expect("an entry in use"))
    }

    pub(super) fn hash_at(&self, at: u32) -> i32 {
        self.node(at, |node| node.hash)
    }

    pub(super) fn next(&self, at: u32) -> u32 {
        self.node(at, |node| node.next)
    }

    pub(super) fn set_next(&self, at: u32, next: u32) {
        self.node(at, |node| node.next = next);
    }

    pub(super) fn pair(&self, at: u32) -> Rc<Pair<K, V>> {
        self.node(at, |node| node.pair.clone())
    }

    pub(super) fn key(&self, at: u32) -> K {
        self.node(at, |node| node.pair.key())
    }

    pub(super) fn value(&self, at: u32) -> V {
        self.node(at, |node| node.pair.value())
    }

    /// How many bins there are.
    pub(super) fn bins(&self) -> usize {
        self.unfilled.check();
        self.bins.borrow().len()
    }

    fn bin(&self, hash: i32) -> usize {
        hash as u32 as usize & (self.bins() - 1)
    }

    pub(super) fn first_of(&self, bin: usize) -> u32 {
        self.bins.borrow()[bin]
    }

    pub(super) fn set_first(&self, bin: usize, at: u32) {
        self.bins.borrow_mut()[bin] = at;
    }

    /// The entries of a bin from `first` on.
    pub(super) fn list(&self, first: u32) -> Vec<u32> {
        let mut list = Vec::new();
        let mut at = first;
        while at != NONE {
            list.push(at);
            at = self.next(at);
        }
        list
    }

    /// Whether the entry at `at` is that of `key`: the same object, or one
    /// it equals.
    pub(super) fn is_key(&self, at: u32, key: &K) -> bool {
        let other = self.key(at);
        if K::PLAIN {
            return key.equals(&other);
        }
        let changes = self.changes();
        let is = same_or_equal(key, &other);
        if self.changes() != changes {
            unsupported("a map that is changed while its keys are compared");
        }
        is
    }

    /// Where the entry of `key` is, whose hash code `spread` gave.
    pub(super) fn find(&self, hash: i32, key: &K) -> u32 {
        if self.len() == 0 {
            return NONE;
        }
        let mut at = self.first_of(self.bin(hash));
        if self.trees.contain(at) {
            return self.find_in_tree(at, hash, key);
        }
        while at != NONE && !(self.hash_at(at) == hash && self.is_key(at, key)) {
            at = self.next(at);
        }
        at
    }

    fn new_node(&self, hash: i32, key: K, value: V) -> u32 {
        self.changed();
        let node = Some(Node {
            hash,
            next: NONE,
            pair: Pair::new(key, value),
        });
        let mut nodes = self.nodes.borrow_mut();
        let free = self.free.borrow_mut().pop();
        let at = free.unwrap_or(nodes.len().max(1) as u32);
        if free.is_some() {
            nodes[at as usize] = node;
        } else {
            if nodes.is_empty() {
                nodes.push(None);
            }
            nodes.push(node);
        }
        drop(nodes);
        if self.order != Order::Bins {
            self.link_last(at);
        }
        at
    }

    /// Adds a key that is not in the map as `put` does.
    pub(super) fn add(&self, (hash, varies): (i32, bool), key: K, value: V) -> u32 {
        if self.bins() == 0 {
            self.grow();
        }
        if varies {
            self.order_varies.set(true);
        }
        let new = self.new_node(hash, key, value);
        let bin = self.bin(hash);
        let first = self.first_of(bin);
        if first == NONE {
            self.set_first(bin, new);
        } else if self.trees.contain(first) {
            self.add_to_tree(bin, new);
        } else {
            let (mut last, mut count) = (first, 1);
            while self.next(last) != NONE {
                last = self.next(last);
                count += 1;
            }
            self.set_next(last, new);
            if count >= LIST_MAX {
                self.crowded(bin);
            }
        }
        self.size.set(self.len() + 1);
        if self.len() as i64 > i64::from(self.limit.get()) {
            self.grow();
        }
        new
    }

    /// `computeIfAbsent`, `compute` and `merge` make room before they look
    /// for the key.
    pub(super) fn make_room(&self) {
        if self.bins() == 0 || self.len() as i64 > i64::from(self.limit.get()) {
            self.grow();
        }
    }

    /// Adds a key that is not in the map as `computeIfAbsent`, `compute` and
    /// `merge` do: at the front of the bin.
    pub(super) fn add_computed(&self, (hash, varies): (i32, bool), key: K, value: V) -> u32 {
        if varies {
            self.order_varies.set(true);
        }
        let new = self.new_node(hash, key, value);
        let bin = self.bin(hash);
        let first = self.first_of(bin);
        if self.trees.contain(first) {
            self.add_to_tree(bin, new);
        } else {
            self.set_next(new, first);
            self.set_first(bin, new);
            if self.list(first).len() >= LIST_MAX - 1 {
                self.crowded(bin);
            }
        }
        self.size.set(self.len() + 1);
        new
    }

    /// Takes the entry at `at` out. `tidy` is for `remove(key)`: an
    /// iterator's `remove()` leaves a bin that is a tree in another order.
    pub(super) fn take(&self, at: u32, tidy: bool) -> Rc<Pair<K, V>> {
        let bin = self.bin(self.hash_at(at));
        if self.trees.contain(at) {
            self.remove_from_tree(bin, at, tidy);
            self.trees.forget(at);
        } else {
            let next = self.next(at);
            let mut before = self.first_of(bin);
            if before == at {
                self.set_first(bin, next);
            } else {
                while self.next(before) != at {
                    before = self.next(before);
                }
                self.set_next(before, next);
            }
        }
        self.changed();
        self.size.set(self.len() - 1);
        if self.order != Order::Bins {
            self.unlink_from_order(at);
            self.links.borrow_mut()[at as usize] = [NONE; 2];
        }
        let pair = self.pair(at);
        self.gone.borrow_mut().push(at);
        self.free_gone();
        pair
    }

    /// The places of the removed entries are free, unless a `forEach` is
    /// at work.
    fn free_gone(&self) {
        if self.at_work.get() > 0 {
            return;
        }
        for at in self.gone.take() {
            let node = self.nodes.borrow_mut()[at as usize].take();
            self.free.borrow_mut().push(at);
            drop(node);
        }
    }

    /// `map.clear()`. The table keeps its size.
    pub(super) fn remove_all_entries(&self) {
        self.changed();
        if self.at_work.get() > 0 {
            for first in self.bins.borrow().iter() {
                self.gone.borrow_mut().extend(self.list(*first));
            }
        } else {
            self.free.take();
            self.links.take();
            drop(self.nodes.take());
        }
        self.bins.borrow_mut().fill(NONE);
        self.trees.clear();
        self.ends.take();
        self.size.set(0);
        self.order_varies.set(false);
    }

    // ------------------------------------------------------- the table

    /// Twice as many bins. The entries of a bin go to two, in their order.
    pub(super) fn grow(&self) {
        let old = self.bins();
        if old >= MAX_SIZE {
            self.limit.set(i32::MAX);
            return;
        }
        let (size, mut limit) = match (old, self.limit.get()) {
            (0, 0) => (FIRST_SIZE, FIRST_LIMIT),
            (0, first) => (first as usize, 0),
            // A small table's limit is counted anew, a larger one's doubled.
            (FIRST_SIZE.., limit) if old * 2 < MAX_SIZE => (old * 2, limit.wrapping_mul(2)),
            _ => (old * 2, 0),
        };
        if limit == 0 {
            let exact = size as f32 * self.load_factor;
            limit = if size < MAX_SIZE && exact < MAX_SIZE as f32 {
                exact as i32
            } else {
                i32::MAX
            };
        }
        self.limit.set(limit);
        self.times_grown.set(self.times_grown.get().wrapping_add(1));
        let bins = self.bins.replace(vec![NONE; size]);
        for (bin, first) in bins.into_iter().enumerate() {
            if first == NONE {
                continue;
            }
            if self.next(first) == NONE {
                // Also when it is a tree of one.
                self.set_first(self.bin(self.hash_at(first)), first);
                continue;
            }
            let is_high = |at: &u32| self.hash_at(*at) as u32 as usize & old != 0;
            let (high, low): (Vec<u32>, Vec<u32>) = self.list(first).into_iter().partition(is_high);
            if self.trees.contain(first) {
                self.split_tree(bin, &low, &high, old);
                continue;
            }
            for (bin, list) in [(bin, low), (bin + old, high)] {
                let mut next = NONE;
                for at in list.into_iter().rev() {
                    self.set_next(at, next);
                    next = at;
                }
                self.set_first(bin, next);
            }
        }
    }

    // ------------------------------- the order of the entries' coming

    fn link_last(&self, at: u32) {
        let mut links = self.links.borrow_mut();
        if links.len() <= at as usize {
            links.resize(at as usize + 1, [NONE; 2]);
        }
        let [first, last] = self.ends.get();
        links[at as usize] = [last, NONE];
        if last != NONE {
            links[last as usize][1] = at;
        }
        self.ends.set([if first == NONE { at } else { first }, at]);
    }

    fn unlink_from_order(&self, at: u32) {
        let mut links = self.links.borrow_mut();
        let [before, after] = links[at as usize];
        let mut ends = self.ends.get();
        match before {
            NONE => ends[0] = after,
            _ => links[before as usize][1] = after,
        }
        match after {
            NONE => ends[1] = before,
            _ => links[after as usize][0] = before,
        }
        self.ends.set(ends);
    }

    /// What every use of an entry that is there does: with the order of use
    /// it goes to the end.
    pub(super) fn touch(&self, at: u32) {
        if self.order == Order::Used && self.ends.get()[1] != at {
            if NoOrder::is_at_work() {
                unsupported(
                    "a use of a LinkedHashMap that keeps the order of use, in an order that \
                     changes from run to run,",
                );
            }
            self.unlink_from_order(at);
            self.link_last(at);
            self.changed();
        }
    }

    // --------------------------------------------------------- walking

    /// Whether a walk stops the program.
    pub(super) fn varies(&self) -> bool {
        self.order == Order::Bins && self.order_varies.get() && self.len() > 1
    }

    fn stop_when_varying(&self) {
        if self.varies() {
            unsupported("the order of this HashMap or HashSet, which changes from run to run,");
        }
    }

    /// The first entry. Where the order changes from run to run, the program
    /// stops.
    fn first(&self) -> u32 {
        self.unfilled.check();
        self.stop_when_varying();
        match self.order {
            Order::Bins => self.first_from(&Cell::new(0)),
            _ => self.ends.get()[0],
        }
    }

    /// The first entry from the bin `bin` on, which then is the one after it.
    fn first_from(&self, bin: &Cell<usize>) -> u32 {
        let bins = self.bins.borrow();
        while let Some(first) = bins.get(bin.get()) {
            bin.set(bin.get() + 1);
            if *first != NONE {
                return *first;
            }
        }
        NONE
    }

    /// The entry after `at`, for an iterator whose next bin is `bin`.
    fn after(&self, at: u32, bin: &Cell<usize>) -> u32 {
        if self.order != Order::Bins {
            return self.links.borrow()[at as usize][1];
        }
        match self.next(at) {
            NONE => self.first_from(bin),
            next => next,
        }
    }

    /// The entries where their order does not matter.
    pub(super) fn pairs(&self) -> Vec<Rc<Pair<K, V>>> {
        let bins = self.bins.borrow().clone();
        let lists = bins.into_iter().flat_map(|first| self.list(first));
        lists.map(|at| self.pair(at)).collect()
    }

    /// `forEach` of a map and its views. It looks for changes at its end
    /// only, and until then goes where the entries lead it: from an entry
    /// that was removed to the one that came after it, and nowhere from the
    /// bins of a table that grew.
    pub(super) fn walk_through(
        &self,
        action: &mut dyn FnMut(Rc<Pair<K, V>>) -> Result<(), Throwable>,
    ) -> Result<(), Throwable> {
        let changes = self.changes();
        self.follow(action)?;
        self.check(changes)
    }

    /// The same for `containsValue`, which never looks for changes.
    pub(super) fn follow<E>(
        &self,
        action: &mut dyn FnMut(Rc<Pair<K, V>>) -> Result<(), E>,
    ) -> Result<(), E> {
        let first = self.first();
        if self.order == Order::Bins {
            return self.follow_bins(self.bins(), action);
        }
        let _work = AtWork::start(self);
        let mut at = first;
        while at != NONE {
            action(self.pair(at))?;
            at = self.links.borrow()[at as usize][1];
        }
        Ok(())
    }

    fn follow_bins<E>(
        &self,
        bins: usize,
        action: &mut dyn FnMut(Rc<Pair<K, V>>) -> Result<(), E>,
    ) -> Result<(), E> {
        let grown = self.times_grown.get();
        let _work = AtWork::start(self);
        for bin in 0..bins {
            if self.times_grown.get() != grown {
                break;
            }
            let mut at = self.first_of(bin);
            while at != NONE {
                action(self.pair(at))?;
                at = self.next(at);
            }
        }
        Ok(())
    }

    fn check(&self, changes: u32) -> Result<(), Throwable> {
        match self.changes() == changes {
            true => Ok(()),
            false => Err(concurrent_modification()),
        }
    }

    /// The numbers of entries that came one after the other in an order that
    /// changes from run to run: where two are in one bin, that order shows.
    pub(super) fn came_in_any_order(&self, entries: &[u32]) {
        let mut bins: Vec<usize> = entries
            .iter()
            .map(|at| self.bin(self.hash_at(*at)))
            .collect();
        bins.sort_unstable();
        if bins.windows(2).any(|two| two[0] == two[1]) {
            self.order_varies.set(true);
        }
    }
}

/// Keeps the removed entries while it is there.
struct AtWork<'a, K: Object, V: Object>(&'a HashTable<K, V>);

impl<K: Object, V: Object> AtWork<'_, K, V> {
    fn start(table: &HashTable<K, V>) -> AtWork<'_, K, V> {
        table.at_work.set(table.at_work.get() + 1);
        AtWork(table)
    }
}

impl<K: Object, V: Object> Drop for AtWork<'_, K, V> {
    fn drop(&mut self) {
        self.0.at_work.set(self.0.at_work.get() - 1);
        self.0.free_gone();
    }
}

/// A stream over the bins of a table.
pub(super) struct Streamed<K: Object, V: Object> {
    table: Rc<HashTable<K, V>>,
    left: Option<Left<K, V>>,
    any_order: bool,
}

/// What is left of a table since a stream looked at it first.
struct Left<K, V> {
    size: usize,
    changes: u32,
    /// The next entry of a bin, and the first bin after it.
    next: Option<(u32, Rc<Pair<K, V>>)>,
    bin: usize,
    bins: usize,
}

impl<K: Object, V: Object> Streamed<K, V> {
    pub(super) fn new(table: Rc<HashTable<K, V>>) -> Streamed<K, V> {
        Streamed {
            table,
            left: None,
            any_order: false,
        }
    }

    fn left(&mut self) -> &mut Left<K, V> {
        let table = &self.table;
        self.left.get_or_insert_with(|| Left {
            size: table.len(),
            changes: table.changes(),
            next: None,
            bin: 0,
            bins: table.bins(),
        })
    }

    fn check_order(&self) {
        if !self.any_order {
            self.table.stop_when_varying();
        }
    }
}

impl<K: Object, V: Object> Source<Rc<Pair<K, V>>> for Streamed<K, V> {
    /// Not known any more once the map has another size than at first.
    fn size(&mut self) -> Option<i64> {
        let size = self.left().size;
        (size == self.table.len()).then_some(size as i64)
    }

    fn all(&mut self, to: &mut Action<'_, Rc<Pair<K, V>>>) -> Result<(), Throwable> {
        self.check_order();
        let Left { changes, bins, .. } = *self.left();
        match bins {
            0 => Ok(()),
            _ => {
                self.table.follow_bins(bins, to)?;
                self.table.check(changes)
            }
        }
    }

    fn one(&mut self, to: &mut Action<'_, Rc<Pair<K, V>>>) -> Result<bool, Throwable> {
        self.check_order();
        let table = self.table.clone();
        let entry = |at| (at != NONE).then(|| (at, table.pair(at)));
        let left = self.left();
        while left.next.is_none() && left.bin < left.bins {
            left.bin += 1;
            left.next = entry(table.first_of(left.bin - 1));
        }
        let Some((at, pair)) = left.next.take() else {
            return Ok(false);
        };
        let changes = left.changes;
        if table.changes() == changes {
            left.next = entry(table.next(at));
        }
        to(pair)?;
        table.check(changes)?;
        Ok(true)
    }

    fn in_any_order(&mut self, varied: &Varied) {
        self.any_order = true;
        varied.set(varied.get() || self.table.varies());
    }
}

/// The iterator over a table: it finds out at `next()` when the map was
/// changed by other means. As in the JDK `hasNext()` does not, so removing
/// the last entry but one in a loop goes unnoticed.
pub(super) struct Cursor<K: Object, V: Object> {
    table: Rc<HashTable<K, V>>,
    next: Cell<u32>,
    /// The bin after that of `next`. It stays when the table grows, which
    /// is no change: then some entries come twice or not at all.
    bin: Cell<usize>,
    current: Cell<u32>,
    changes: Cell<u32>,
}

impl<K: Object, V: Object> Cursor<K, V> {
    pub(super) fn new(table: Rc<HashTable<K, V>>) -> Cursor<K, V> {
        let first = table.first();
        let bin = match first {
            NONE => 0,
            _ if table.order == Order::Bins => table.bin(table.hash_at(first)) + 1,
            _ => 0,
        };
        Cursor {
            next: Cell::new(first),
            bin: Cell::new(bin),
            current: Cell::new(NONE),
            changes: Cell::new(table.changes()),
            table,
        }
    }

    fn check(&self) -> Result<(), Throwable> {
        self.table.check(self.changes.get())
    }
}

impl<K: Object, V: Object> Iterate<Rc<Pair<K, V>>> for Cursor<K, V> {
    fn has_next(&self) -> bool {
        self.next.get() != NONE
    }

    fn next(&self) -> Result<Rc<Pair<K, V>>, Throwable> {
        self.check()?;
        let at = self.next.get();
        if at == NONE {
            return Err(no_such_element());
        }
        self.next.set(self.table.after(at, &self.bin));
        self.current.set(at);
        Ok(self.table.pair(at))
    }

    fn remove(&self) -> Result<(), Throwable> {
        if self.current.get() == NONE {
            return Err(illegal_state());
        }
        self.check()?;
        self.table.take(self.current.take(), false);
        self.changes.set(self.table.changes());
        Ok(())
    }
}
