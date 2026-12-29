//! The bins of a `HashMap` that hold so many entries that the JDK keeps a
//! red-black tree over them. The list of such a bin goes on, in the order
//! of the entries in the tree's history: the root is moved to its front.

use std::cell::RefCell;

use super::hash_table::HashTable;
use super::red_black::{LEFT, NONE, RIGHT, RedBlack};
use super::{Object, unsupported};

/// A list that reaches more entries than this becomes a tree...
pub(super) const LIST_MAX: usize = 8;
/// ... if the table has this many bins; a smaller one grows instead.
const TREE_MIN_SIZE: usize = 64;
/// A tree that a growing table leaves with this many becomes a list.
const TREE_MIN: usize = 6;

/// The trees of a table, by the number of the entry. All is empty before
/// the first tree.
#[derive(Default)]
pub(super) struct Trees {
    shape: RedBlack,
    /// The entry before each one in the list of its bin; `None` outside a
    /// tree.
    prevs: RefCell<Vec<Option<u32>>>,
}

impl Trees {
    pub(super) fn contain(&self, at: u32) -> bool {
        let prevs = self.prevs.borrow();
        prevs.get(at as usize).is_some_and(Option::is_some)
    }

    fn prev(&self, at: u32) -> u32 {
        self.prevs.borrow()[at as usize].unwrap_or(NONE)
    }

    fn set_prev(&self, at: u32, prev: Option<u32>) {
        let mut prevs = self.prevs.borrow_mut();
        if prevs.len() <= at as usize {
            prevs.resize(at as usize + 1, None);
        }
        prevs[at as usize] = prev;
    }

    /// The entry is in no tree any more.
    pub(super) fn forget(&self, at: u32) {
        if self.contain(at) {
            self.set_prev(at, None);
        }
    }

    /// Takes the trees of `other`.
    pub(super) fn become_those_of(&self, other: &Trees) {
        self.shape.become_that_of(&other.shape);
        self.prevs.replace(other.prevs.take());
    }

    pub(super) fn clear(&self) {
        self.prevs.borrow_mut().clear();
    }
}

impl<K: Object, V: Object> HashTable<K, V> {
    /// The order of two keys with one hash code; `null` comes first.
    fn compare(&self, a: &K, b: &K) -> std::cmp::Ordering {
        if a.is_null() || b.is_null() {
            return b.is_null().cmp(&a.is_null());
        }
        let changes = self.changes();
        let order = a.compare_to(b).unwrap_or(0).cmp(&0);
        if self.changes() != changes {
            unsupported("a map that is changed while its keys are compared");
        }
        order
    }

    /// Finds a key in the tree of the bin that starts with `first`.
    pub(super) fn find_in_tree(&self, first: u32, hash: i32, key: &K) -> u32 {
        self.find_below(self.trees.shape.root(first), hash, key)
    }

    fn find_below(&self, mut at: u32, hash: i32, key: &K) -> u32 {
        while at != NONE {
            let mut order = hash.cmp(&self.hash_at(at));
            if order.is_eq() {
                if self.is_key(at, key) {
                    return at;
                }
                let children = [LEFT, RIGHT].map(|side| self.trees.shape.child(at, side));
                if children.contains(&NONE) {
                    at = children[LEFT].max(children[RIGHT]);
                    continue;
                }
                order = self.compare(key, &self.key(at));
                if order.is_eq() {
                    // Nothing says on which side it is.
                    let found = self.find_below(children[RIGHT], hash, key);
                    if found != NONE {
                        return found;
                    }
                }
            }
            let side = if order.is_gt() { RIGHT } else { LEFT };
            at = self.trees.shape.child(at, side);
        }
        NONE
    }

    /// A list got too long: a tree, or a larger table when it is small.
    pub(super) fn crowded(&self, bin: usize) {
        if self.bins() < TREE_MIN_SIZE {
            self.grow();
        } else {
            self.make_tree(bin);
        }
    }

    /// Makes `list` the entries of a bin, in this order.
    fn set_list(&self, bin: usize, list: &[u32]) {
        self.set_first(bin, list.first().copied().unwrap_or(NONE));
        for (i, at) in list.iter().enumerate() {
            self.set_next(*at, list.get(i + 1).copied().unwrap_or(NONE));
            if self.trees.contain(*at) {
                let prev = if i == 0 { NONE } else { list[i - 1] };
                self.trees.set_prev(*at, Some(prev));
            }
        }
    }

    /// Makes the list of a bin a tree, adding its entries in their order.
    fn make_tree(&self, bin: usize) {
        let list = self.list(self.first_of(bin));
        for at in &list {
            self.trees.shape.plant(*at);
            self.trees.set_prev(*at, Some(NONE));
        }
        self.set_list(bin, &list);
        let mut root = list[0];
        for at in &list[1..] {
            let (parent, side) = self.place(root, *at);
            root = self.trees.shape.attach(*at, parent, side);
        }
        self.root_to_front(bin, root);
    }

    /// Makes a tree a list.
    fn make_list(&self, bin: usize, list: &[u32]) {
        for at in list {
            self.trees.forget(*at);
        }
        self.set_list(bin, list);
    }

    /// The entries of a tree go to two bins of a table that grew.
    pub(super) fn split_tree(&self, bin: usize, low: &[u32], high: &[u32], old: usize) {
        let split = !low.is_empty() && !high.is_empty();
        for (bin, list) in [(bin, low), (bin + old, high)] {
            if list.len() <= TREE_MIN {
                self.make_list(bin, list);
            } else {
                self.set_list(bin, list);
                if split {
                    self.make_tree(bin);
                }
            }
        }
    }

    /// Below which entry of the tree, and on which side, `new` belongs.
    fn place(&self, root: u32, new: u32) -> (u32, usize) {
        let mut parent = root;
        loop {
            let mut order = self.hash_at(new).cmp(&self.hash_at(parent));
            if order.is_eq() {
                order = self.compare(&self.key(new), &self.key(parent));
            }
            if order.is_eq() {
                // The JDK goes by where the two objects are in memory.
                self.order_varies.set(true);
            }
            let side = if order.is_gt() { RIGHT } else { LEFT };
            match self.trees.shape.child(parent, side) {
                NONE => return (parent, side),
                child => parent = child,
            }
        }
    }

    /// Adds an entry to the tree of a bin: in the list it comes right after
    /// its parent in the tree.
    pub(super) fn add_to_tree(&self, bin: usize, new: u32) {
        let root = self.trees.shape.root(self.first_of(bin));
        let (parent, side) = self.place(root, new);
        let next = self.next(parent);
        self.trees.shape.plant(new);
        self.trees.set_prev(new, Some(parent));
        self.set_next(new, next);
        self.set_next(parent, new);
        if next != NONE {
            self.trees.set_prev(next, Some(new));
        }
        let root = self.trees.shape.attach(new, parent, side);
        self.root_to_front(bin, root);
    }

    fn root_to_front(&self, bin: usize, root: u32) {
        let first = self.first_of(bin);
        if first == root {
            return;
        }
        self.unlink(root);
        self.set_first(bin, root);
        self.set_next(root, first);
        self.trees.set_prev(root, Some(NONE));
        self.trees.set_prev(first, Some(root));
    }

    /// Takes an entry of a tree out of the list, unless it is the first.
    fn unlink(&self, at: u32) {
        let (prev, next) = (self.trees.prev(at), self.next(at));
        if prev != NONE {
            self.set_next(prev, next);
        }
        if next != NONE {
            self.trees.set_prev(next, Some(prev));
        }
    }

    /// Takes an entry out of the tree of its bin. With `tidy` a tree that is
    /// small by its shape becomes a list, and the root goes to the front.
    pub(super) fn remove_from_tree(&self, bin: usize, at: u32, tidy: bool) {
        let shape = &self.trees.shape;
        let root = shape.root(at);
        if self.first_of(bin) == at {
            self.set_first(bin, self.next(at));
        }
        self.unlink(at);
        let first = self.first_of(bin);
        if first == NONE {
            return;
        }
        let left = shape.child(root, LEFT);
        let small =
            shape.child(root, RIGHT) == NONE || left == NONE || shape.child(left, LEFT) == NONE;
        if tidy && small {
            self.make_list(bin, &self.list(first));
            return;
        }
        if shape.has_two_children(at) {
            shape.swap_places(at, shape.beside(at, RIGHT));
        }
        shape.detach(at);
        if tidy {
            self.root_to_front(bin, shape.root(first));
        }
    }
}
