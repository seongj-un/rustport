//! What is under `java.util.HashMap` and `HashSet`: a table that puts its
//! entries where the JDK does, so that a walk over it meets them in the
//! same order.
//!
//! The order a Java program sees is the order of the bins, and in a bin the
//! order of its list. That depends on the whole history of the map: its
//! first size, when it grew, which entries were removed, and for a bin with
//! many entries on the shape of the red-black tree the JDK keeps over it,
//! whose root it moves to the front of the list.

use super::{JString, Object, Throwable, float, hash};

/// No entry. The entries are counted from 1.
const NONE: u32 = 0;

/// Bins a table has at first, and the entries it takes before it grows.
const FIRST_SIZE: usize = 16;
const FIRST_LIMIT: i32 = 12;

const MAX_SIZE: usize = 1 << 30;

/// A list that reaches more entries than this becomes a tree...
const LIST_MAX: usize = 8;
/// ... if the table has this many bins; a smaller one grows instead.
const TREE_MIN_SIZE: usize = 64;
/// A tree that a growing table leaves with this many becomes a list.
const TREE_MIN: usize = 6;

/// Where an entry of a map is. It holds until that entry is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry(pub(super) u32);

impl Entry {
    pub(super) fn new(at: u32) -> Option<Entry> {
        (at != NONE).then_some(Entry(at))
    }
}

struct Node<K, V> {
    /// The key's hash code with its upper half mixed into the lower.
    hash: i32,
    /// The next entry of the bin.
    next: u32,
    key: K,
    value: V,
}

/// The place of an entry in the tree of its bin. A list has none.
#[derive(Clone, Copy, Default)]
struct Branch {
    in_tree: bool,
    red: bool,
    parent: u32,
    /// Left and right.
    children: [u32; 2],
    /// The entry before this one in the list of the bin.
    prev: u32,
}

/// The entries of a `HashMap`, or of a `HashSet` with `()` for the values,
/// in the JDK's order. It has no `null`: a map that may hold it has an
/// `Option` for its keys or values.
pub struct RawHashMap<K, V> {
    /// All entries by their number; a removed one leaves its place free.
    nodes: Vec<Option<Node<K, V>>>,
    free: Vec<u32>,
    /// The first entry of each bin. Empty before the first entry comes.
    bins: Vec<u32>,
    /// The trees, by the number of the entry. Empty before the first tree.
    branches: Vec<Branch>,
    size: usize,
    /// With more entries than this the table grows. Before there are bins it
    /// is how many there will be, or 0.
    limit: i32,
    load_factor: f32,
    /// Counts the entries added and removed, for `Cursor`.
    changes: u32,
    /// Whether the JDK's order changes from run to run.
    order_varies: bool,
}

/// The next power of two, at least 1.
fn table_size(capacity: i32) -> i32 {
    (capacity.max(1) as usize).next_power_of_two().min(MAX_SIZE) as i32
}

/// A side of a tree and the one across from it.
const LEFT: usize = 0;
const RIGHT: usize = 1;

impl<K, V> Default for RawHashMap<K, V> {
    fn default() -> RawHashMap<K, V> {
        RawHashMap {
            nodes: Vec::new(),
            free: Vec::new(),
            bins: Vec::new(),
            branches: Vec::new(),
            size: 0,
            limit: 0,
            load_factor: 0.75,
            changes: 0,
            order_varies: false,
        }
    }
}

impl<K: Object, V> RawHashMap<K, V> {
    /// `new HashMap<>()`, `new HashSet<>()`.
    pub fn new() -> RawHashMap<K, V> {
        RawHashMap::default()
    }

    /// `new HashMap<>(capacity)`, `new HashSet<>(capacity)`.
    pub fn with_capacity(capacity: i32) -> Result<RawHashMap<K, V>, Throwable> {
        RawHashMap::with_load_factor(capacity, 0.75)
    }

    /// `new HashMap<>(capacity, loadFactor)`.
    pub fn with_load_factor(
        capacity: i32,
        load_factor: f32,
    ) -> Result<RawHashMap<K, V>, Throwable> {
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
        Ok(RawHashMap {
            limit: table_size(capacity),
            load_factor,
            ..RawHashMap::default()
        })
    }

    /// The empty set that `new HashSet<>(collection)` adds its `count`
    /// elements to.
    pub fn for_elements(count: i32) -> RawHashMap<K, V> {
        let mut set = RawHashMap::default();
        set.reserve(count.max(FIRST_LIMIT));
        set
    }

    /// Makes room as `putAll(map)` and `new HashMap<>(map)` do before they
    /// put the `count` entries of `map`.
    pub fn reserve(&mut self, count: i32) {
        if count <= 0 {
            return;
        }
        if self.bins.is_empty() {
            let capacity = (f64::from(count) / f64::from(self.load_factor)).ceil() as i32;
            if capacity > self.limit {
                self.limit = table_size(capacity);
            }
        } else {
            while count > self.limit && self.bins.len() < MAX_SIZE {
                self.grow();
            }
        }
    }

    /// `map.size()`.
    pub fn size(&self) -> i32 {
        self.size as i32
    }

    /// `map.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// Where the entry of `key` is.
    pub fn find(&self, key: &K) -> Option<Entry> {
        if self.size == 0 {
            return None;
        }
        let hash = spread(key);
        let mut at = self.bins[self.bin(hash)];
        if self.in_tree(at) {
            return Entry::new(self.find_in_tree(self.root(at), hash, key));
        }
        while at != NONE {
            let node = self.node(at);
            if node.hash == hash && node.key.equals(key) {
                break;
            }
            at = node.next;
        }
        Entry::new(at)
    }

    /// `map.get(key)`: `None` when there is no such key.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.find(key).map(|at| self.value(at))
    }

    /// `map.containsKey(key)`, `set.contains(key)`.
    pub fn contains_key(&self, key: &K) -> bool {
        self.find(key).is_some()
    }

    /// The key of an entry.
    pub fn key(&self, at: Entry) -> &K {
        &self.node(at.0).key
    }

    /// The value of an entry.
    pub fn value(&self, at: Entry) -> &V {
        &self.node(at.0).value
    }

    /// The value of an entry, to change it: `entry.setValue(value)`.
    pub fn value_mut(&mut self, at: Entry) -> &mut V {
        &mut self.node_mut(at.0).value
    }

    /// `map.put(key, value)`, `set.add(key)`: the value that was there. The
    /// key that was there stays.
    pub fn put(&mut self, key: K, value: V) -> Option<V> {
        match self.find(&key) {
            Some(at) => Some(std::mem::replace(self.value_mut(at), value)),
            None => {
                self.add(key, value);
                None
            }
        }
    }

    /// The part of `put` for a key that is not in the map.
    pub fn add(&mut self, key: K, value: V) -> Entry {
        if self.bins.is_empty() {
            self.grow();
        }
        let hash = spread(&key);
        let new = self.new_node(hash, key, value);
        let bin = self.bin(hash);
        let first = self.bins[bin];
        if first == NONE {
            self.bins[bin] = new;
        } else if self.in_tree(first) {
            self.add_to_tree(bin, new);
        } else {
            let (mut last, mut count) = (first, 1);
            while self.node(last).next != NONE {
                last = self.node(last).next;
                count += 1;
            }
            self.node_mut(last).next = new;
            if count >= LIST_MAX {
                self.crowded(bin);
            }
        }
        self.size += 1;
        if self.size as i64 > i64::from(self.limit) {
            self.grow();
        }
        Entry(new)
    }

    /// The first half of `computeIfAbsent`, `compute` and `merge`: where the
    /// key is, after making room as these do before they look. The function
    /// they were given runs next, and may look at the map; after it
    /// [`changes`](Walk::changes) must be the same (else it is a
    /// `ConcurrentModificationException`).
    pub fn find_to_compute(&mut self, key: &K) -> Option<Entry> {
        if self.bins.is_empty() || self.size as i64 > i64::from(self.limit) {
            self.grow();
        }
        self.find(key)
    }

    /// The second half of `computeIfAbsent`, `compute` and `merge` for a key
    /// that [`find_to_compute`](RawHashMap::find_to_compute) did not find.
    /// Unlike `put`, these add at the front of the bin.
    pub fn add_computed(&mut self, key: K, value: V) -> Entry {
        let hash = spread(&key);
        let new = self.new_node(hash, key, value);
        let bin = self.bin(hash);
        let first = self.bins[bin];
        if self.in_tree(first) {
            self.add_to_tree(bin, new);
        } else {
            self.node_mut(new).next = first;
            self.bins[bin] = new;
            if self.list(first).count() >= LIST_MAX - 1 {
                self.crowded(bin);
            }
        }
        self.size += 1;
        Entry(new)
    }

    /// `map.remove(key)`, `set.remove(key)`: the entry that was there.
    pub fn remove(&mut self, key: &K) -> Option<(K, V)> {
        let at = self.find(key)?;
        Some(self.take(at.0, true))
    }

    /// `iterator.remove()`, and so `removeIf` and `retainAll`: these leave
    /// the bin in another order than `remove` does. The entry must be there.
    pub fn remove_at(&mut self, at: Entry) -> (K, V) {
        self.take(at.0, false)
    }

    /// `map.clear()`. The table keeps its size.
    pub fn clear(&mut self) {
        self.changes = self.changes.wrapping_add(1);
        self.nodes.clear();
        self.free.clear();
        self.branches.clear();
        self.bins.fill(NONE);
        self.size = 0;
        self.order_varies = false;
    }

    /// The entries in the order of the JDK.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let first = self.first();
        std::iter::successors(first, |at| self.after(*at)).map(|at| (self.key(at), self.value(at)))
    }

    // -------------------------------------------------------- entries

    fn node(&self, at: u32) -> &Node<K, V> {
        self.nodes[at as usize].as_ref().expect("an entry in use")
    }

    fn node_mut(&mut self, at: u32) -> &mut Node<K, V> {
        self.nodes[at as usize].as_mut().expect("an entry in use")
    }

    fn new_node(&mut self, hash: i32, key: K, value: V) -> u32 {
        self.changes = self.changes.wrapping_add(1);
        self.order_varies |= hash::of_key(&key).1;
        let node = Some(Node {
            hash,
            next: NONE,
            key,
            value,
        });
        if let Some(at) = self.free.pop() {
            self.nodes[at as usize] = node;
            return at;
        }
        if self.nodes.is_empty() {
            self.nodes.push(None);
        }
        self.nodes.push(node);
        (self.nodes.len() - 1) as u32
    }

    fn bin(&self, hash: i32) -> usize {
        hash as u32 as usize & (self.bins.len() - 1)
    }

    /// The entries of a bin from `first` on.
    fn list(&self, first: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors(Entry::new(first), |at| Entry::new(self.node(at.0).next))
            .map(|at| at.0)
    }

    /// Makes `list` the entries of a bin, in this order.
    fn set_list(&mut self, bin: usize, list: &[u32]) {
        self.bins[bin] = list.first().copied().unwrap_or(NONE);
        for (i, at) in list.iter().enumerate() {
            self.node_mut(*at).next = list.get(i + 1).copied().unwrap_or(NONE);
            if self.in_tree(*at) {
                self.branches[*at as usize].prev = if i == 0 { NONE } else { list[i - 1] };
            }
        }
    }

    fn take(&mut self, at: u32, tidy: bool) -> (K, V) {
        let bin = self.bin(self.node(at).hash);
        if self.in_tree(at) {
            self.remove_from_tree(bin, at, tidy);
        } else {
            let next = self.node(at).next;
            let mut before = self.bins[bin];
            if before == at {
                self.bins[bin] = next;
            } else {
                while self.node(before).next != at {
                    before = self.node(before).next;
                }
                self.node_mut(before).next = next;
            }
        }
        if let Some(branch) = self.branches.get_mut(at as usize) {
            *branch = Branch::default();
        }
        self.changes = self.changes.wrapping_add(1);
        self.size -= 1;
        self.free.push(at);
        let node = self.nodes[at as usize].take().expect("an entry in use");
        (node.key, node.value)
    }

    // ------------------------------------------------------- the table

    /// Twice as many bins. The entries of a bin go to two, in their order.
    fn grow(&mut self) {
        let old = self.bins.len();
        if old >= MAX_SIZE {
            self.limit = i32::MAX;
            return;
        }
        let (size, mut limit) = match (old, self.limit) {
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
        self.limit = limit;
        let bins = std::mem::replace(&mut self.bins, vec![NONE; size]);
        for (bin, first) in bins.into_iter().enumerate() {
            if first == NONE {
                continue;
            }
            if self.node(first).next == NONE {
                // Also when it is a tree of one.
                let bin = self.bin(self.node(first).hash);
                self.bins[bin] = first;
                continue;
            }
            if !self.in_tree(first) {
                let (mut lasts, mut at) = ([NONE; 2], first);
                while at != NONE {
                    let half = usize::from(self.is_high(at, old));
                    match lasts[half] {
                        NONE => self.bins[bin + half * old] = at,
                        last => self.node_mut(last).next = at,
                    }
                    lasts[half] = at;
                    at = std::mem::replace(&mut self.node_mut(at).next, NONE);
                }
                continue;
            }
            let (high, low): (Vec<u32>, Vec<u32>) =
                self.list(first).partition(|at| self.is_high(*at, old));
            let split = !low.is_empty() && !high.is_empty();
            for (bin, list) in [(bin, low), (bin + old, high)] {
                if list.len() <= TREE_MIN {
                    self.make_list(bin, &list);
                } else {
                    self.set_list(bin, &list);
                    if split {
                        self.make_tree(bin);
                    }
                }
            }
        }
    }

    /// Whether an entry goes to the upper of the two bins that each of
    /// `old` bins becomes.
    fn is_high(&self, at: u32, old: usize) -> bool {
        self.node(at).hash as u32 as usize & old != 0
    }

    /// A list got too long: a tree, or a larger table when it is small.
    fn crowded(&mut self, bin: usize) {
        if self.bins.len() < TREE_MIN_SIZE {
            self.grow();
        } else {
            self.make_tree(bin);
        }
    }

    // ------------------------------------------------------- the trees

    fn in_tree(&self, at: u32) -> bool {
        self.branches.get(at as usize).is_some_and(|b| b.in_tree)
    }

    fn branch(&mut self, at: u32) -> &mut Branch {
        &mut self.branches[at as usize]
    }

    fn parent(&self, at: u32) -> u32 {
        self.branches[at as usize].parent
    }

    fn child(&self, at: u32, side: usize) -> u32 {
        self.branches[at as usize].children[side]
    }

    /// Whether there is an entry and it is red.
    fn is_red(&self, at: u32) -> bool {
        at != NONE && self.branches[at as usize].red
    }

    fn root(&self, mut at: u32) -> u32 {
        while self.parent(at) != NONE {
            at = self.parent(at);
        }
        at
    }

    fn find_in_tree(&self, mut at: u32, hash: i32, key: &K) -> u32 {
        while at != NONE {
            let node = self.node(at);
            if node.hash == hash && node.key.equals(key) {
                return at;
            }
            let order = hash.cmp(&node.hash);
            let order = if order.is_eq() {
                compare(key, &node.key).unwrap_or(order)
            } else {
                order
            };
            if order.is_eq() {
                // Nothing says on which side it is.
                let found = self.find_in_tree(self.child(at, RIGHT), hash, key);
                if found != NONE {
                    return found;
                }
            }
            at = self.child(at, if order.is_gt() { RIGHT } else { LEFT });
        }
        NONE
    }

    /// Makes the list of a bin a tree, adding its entries in their order.
    fn make_tree(&mut self, bin: usize) {
        let list: Vec<u32> = self.list(self.bins[bin]).collect();
        self.branches.resize(self.nodes.len(), Branch::default());
        for at in &list {
            *self.branch(*at) = Branch {
                in_tree: true,
                ..Branch::default()
            };
        }
        self.set_list(bin, &list);
        let mut root = list[0];
        for at in &list[1..] {
            let (parent, side) = self.place(root, *at);
            root = self.attach(*at, parent, side);
        }
        self.root_to_front(bin, root);
    }

    /// Makes a tree a list.
    fn make_list(&mut self, bin: usize, list: &[u32]) {
        for at in list {
            *self.branch(*at) = Branch::default();
        }
        self.set_list(bin, list);
    }

    /// Below which entry of the tree, and on which side, `new` belongs.
    fn place(&mut self, root: u32, new: u32) -> (u32, usize) {
        let mut parent = root;
        loop {
            let (a, b) = (self.node(new), self.node(parent));
            let mut order = a.hash.cmp(&b.hash);
            if order.is_eq() {
                order = compare(&a.key, &b.key).unwrap_or(order);
            }
            if order.is_eq() {
                // The JDK goes by where the two objects are in memory.
                self.order_varies = true;
            }
            let side = if order.is_gt() { RIGHT } else { LEFT };
            match self.child(parent, side) {
                NONE => return (parent, side),
                child => parent = child,
            }
        }
    }

    /// Adds an entry to the tree of a bin: in the list it comes right after
    /// its parent in the tree.
    fn add_to_tree(&mut self, bin: usize, new: u32) {
        let root = self.root(self.bins[bin]);
        let (parent, side) = self.place(root, new);
        self.branches.resize(self.nodes.len(), Branch::default());
        let next = self.node(parent).next;
        *self.branch(new) = Branch {
            in_tree: true,
            prev: parent,
            ..Branch::default()
        };
        self.node_mut(new).next = next;
        self.node_mut(parent).next = new;
        if next != NONE {
            self.branch(next).prev = new;
        }
        let root = self.attach(new, parent, side);
        self.root_to_front(bin, root);
    }

    fn root_to_front(&mut self, bin: usize, root: u32) {
        let first = self.bins[bin];
        if first == root {
            return;
        }
        self.unlink(root);
        self.bins[bin] = root;
        self.node_mut(root).next = first;
        self.branch(root).prev = NONE;
        self.branch(first).prev = root;
    }

    /// Takes an entry of a tree out of the list, unless it is the first.
    fn unlink(&mut self, at: u32) {
        let (prev, next) = (self.branches[at as usize].prev, self.node(at).next);
        if prev != NONE {
            self.node_mut(prev).next = next;
        }
        if next != NONE {
            self.branch(next).prev = prev;
        }
    }

    /// Takes an entry out of the tree of its bin. With `tidy` a tree that is
    /// small by its shape becomes a list, and the root goes to the front.
    fn remove_from_tree(&mut self, bin: usize, at: u32, tidy: bool) {
        let root = self.root(at);
        if self.bins[bin] == at {
            self.bins[bin] = self.node(at).next;
        }
        self.unlink(at);
        let first = self.bins[bin];
        if first == NONE {
            return;
        }
        let left = self.child(root, LEFT);
        let small =
            self.child(root, RIGHT) == NONE || left == NONE || self.child(left, LEFT) == NONE;
        if tidy && small {
            let list: Vec<u32> = self.list(first).collect();
            self.make_list(bin, &list);
            return;
        }
        self.detach(at);
        if tidy {
            let root = self.root(first);
            self.root_to_front(bin, root);
        }
    }

    /// Puts `new` in the place of `old` below the parent of `old`.
    fn replace_child(&mut self, parent: u32, old: u32, new: u32) {
        if parent != NONE {
            let side = usize::from(self.child(parent, RIGHT) == old);
            self.branch(parent).children[side] = new;
        }
        if new != NONE {
            self.branch(new).parent = parent;
        }
    }

    /// Moves `at` down to `side`; its child across comes up.
    fn rotate(&mut self, at: u32, side: usize) {
        let up = self.child(at, 1 - side);
        let inner = self.child(up, side);
        self.replace_child(self.parent(at), at, up);
        self.branch(at).children[1 - side] = inner;
        if inner != NONE {
            self.branch(inner).parent = at;
        }
        self.branch(up).children[side] = at;
        self.branch(at).parent = up;
    }

    /// Adds a leaf and restores the colors; the root of the tree.
    fn attach(&mut self, new: u32, parent: u32, side: usize) -> u32 {
        self.branch(parent).children[side] = new;
        self.branch(new).parent = parent;
        self.branch(new).red = true;
        let mut at = new;
        loop {
            let parent = self.parent(at);
            if !self.is_red(parent) {
                break;
            }
            // A red one is never the root.
            let above = self.parent(parent);
            let side = usize::from(self.child(above, RIGHT) == parent);
            let uncle = self.child(above, 1 - side);
            self.branch(above).red = true;
            if self.is_red(uncle) {
                self.branch(uncle).red = false;
                self.branch(parent).red = false;
                at = above;
                continue;
            }
            let mut top = parent;
            if self.child(parent, 1 - side) == at {
                self.rotate(parent, side);
                top = at;
            }
            self.branch(top).red = false;
            self.rotate(above, 1 - side);
            break;
        }
        let root = self.root(at);
        self.branch(root).red = false;
        root
    }

    /// Takes an entry out of the tree and restores the colors.
    fn detach(&mut self, at: u32) {
        if self.child(at, LEFT) != NONE && self.child(at, RIGHT) != NONE {
            let mut after = self.child(at, RIGHT);
            while self.child(after, LEFT) != NONE {
                after = self.child(after, LEFT);
            }
            self.swap_places(at, after);
        }
        let only = self.child(at, LEFT).max(self.child(at, RIGHT));
        let was_red = self.branches[at as usize].red;
        if only != NONE {
            self.replace_child(self.parent(at), at, only);
        }
        if !was_red {
            self.restore_black(if only != NONE { only } else { at });
        }
        if only == NONE {
            self.replace_child(self.parent(at), at, NONE);
        }
    }

    /// Swaps the places and colors of an entry and one below it.
    fn swap_places(&mut self, upper: u32, lower: u32) {
        let (a, b) = (self.branches[upper as usize], self.branches[lower as usize]);
        self.replace_child(a.parent, upper, lower);
        let other = |at: u32| if at == lower { upper } else { at };
        let children = a.children.map(other);
        self.branch(lower).red = a.red;
        self.branch(lower).children = children;
        self.branch(upper).red = b.red;
        self.branch(upper).children = b.children;
        if b.parent != upper {
            self.replace_child(b.parent, lower, upper);
        }
        for (parent, children) in [(lower, children), (upper, b.children)] {
            for child in children {
                if child != NONE {
                    self.branch(child).parent = parent;
                }
            }
        }
    }

    /// The paths through `at` have one black entry too few. So there is
    /// always one across from it.
    fn restore_black(&mut self, mut at: u32) {
        while self.parent(at) != NONE && !self.is_red(at) {
            let parent = self.parent(at);
            let side = usize::from(self.child(parent, RIGHT) == at);
            let mut across = self.child(parent, 1 - side);
            if self.is_red(across) {
                self.branch(across).red = false;
                self.branch(parent).red = true;
                self.rotate(parent, side);
                across = self.child(parent, 1 - side);
            }
            let (near, far) = (self.child(across, side), self.child(across, 1 - side));
            if !self.is_red(near) && !self.is_red(far) {
                self.branch(across).red = true;
                at = parent;
                continue;
            }
            if !self.is_red(far) {
                self.branch(near).red = false;
                self.branch(across).red = true;
                self.rotate(across, 1 - side);
                across = near;
            }
            self.branch(across).red = self.is_red(parent);
            let far = self.child(across, 1 - side);
            if far != NONE {
                self.branch(far).red = false;
            }
            self.branch(parent).red = false;
            self.rotate(parent, side);
            return;
        }
        self.branch(at).red = false;
    }
}

/// The order of two keys with one hash code; `null` comes first.
fn compare<K: Object>(a: &K, b: &K) -> Option<std::cmp::Ordering> {
    if a.is_null() || b.is_null() {
        return Some(b.is_null().cmp(&a.is_null()));
    }
    a.compare_to(b).map(|order| order.cmp(&0))
}

/// The hash code as the table uses it. `null` has 0, as `None` gives it.
fn spread(key: &impl Object) -> i32 {
    let hash = key.hash_code();
    hash ^ super::ushr(hash, 16)
}

/// `map.clone()`: the entries put into a new table, not the table copied.
impl<K: Object + Clone, V: Clone> Clone for RawHashMap<K, V> {
    fn clone(&self) -> RawHashMap<K, V> {
        let mut copy = RawHashMap {
            load_factor: self.load_factor,
            ..RawHashMap::default()
        };
        copy.reserve(self.size());
        for at in self.bins.iter().flat_map(|first| self.list(*first)) {
            let node = self.node(at);
            copy.add(node.key.clone(), node.value.clone());
        }
        copy.order_varies |= self.order_varies;
        copy
    }
}

/// A map to walk over entry by entry, with [`Cursor`].
pub trait Walk {
    /// The first entry.
    fn first(&self) -> Option<Entry>;

    /// The entry after this one.
    fn after(&self, at: Entry) -> Option<Entry>;

    /// Counts what an iterator must not miss: entries added and removed.
    fn changes(&self) -> u32;

    /// `iterator.remove()`.
    fn remove_walked(&mut self, at: Entry);
}

impl<K: Object, V> Walk for RawHashMap<K, V> {
    fn first(&self) -> Option<Entry> {
        if self.order_varies && self.size > 1 {
            super::unsupported(
                "the order of this HashMap or HashSet, which changes from run to run,",
            );
        }
        self.bins
            .iter()
            .find(|first| **first != NONE)
            .map(|first| Entry(*first))
    }

    fn after(&self, at: Entry) -> Option<Entry> {
        let node = self.node(at.0);
        if node.next != NONE {
            return Some(Entry(node.next));
        }
        self.bins[self.bin(node.hash) + 1..]
            .iter()
            .find(|first| **first != NONE)
            .map(|first| Entry(*first))
    }

    fn changes(&self) -> u32 {
        self.changes
    }

    fn remove_walked(&mut self, at: Entry) {
        self.remove_at(at);
    }
}

/// A Java iterator over a map or set. It does not hold on to the map, which
/// the program may change at the same time, and finds out when it did.
#[derive(Debug, Clone)]
pub struct Cursor {
    next: Option<Entry>,
    current: Option<Entry>,
    changes: u32,
}

impl Cursor {
    /// `map.keySet().iterator()`, and those of `values()` and `entrySet()`.
    pub fn new(map: &impl Walk) -> Cursor {
        Cursor {
            next: map.first(),
            current: None,
            changes: map.changes(),
        }
    }

    /// `iterator.hasNext()`.
    pub fn has_next(&self) -> bool {
        self.next.is_some()
    }

    /// `iterator.next()`: `ConcurrentModificationException` when an entry
    /// came or went without this iterator, `NoSuchElementException` at the
    /// end. A loop over the map calls [`Cursor::has_next`] first, so removing
    /// the entry before the last one the loop sees may go unnoticed.
    pub fn next(&mut self, map: &impl Walk) -> Result<Entry, Throwable> {
        self.check(map)?;
        let Some(at) = self.next else {
            return Err(Throwable::without_message(
                "java.util.NoSuchElementException",
            ));
        };
        self.next = map.after(at);
        self.current = Some(at);
        Ok(at)
    }

    /// `iterator.remove()`: `IllegalStateException` without a `next()`
    /// before it.
    pub fn remove(&mut self, map: &mut impl Walk) -> Result<(), Throwable> {
        let Some(at) = self.current else {
            return Err(Throwable::without_message(
                "java.lang.IllegalStateException",
            ));
        };
        self.check(map)?;
        map.remove_walked(at);
        self.current = None;
        self.changes = map.changes();
        Ok(())
    }

    fn check(&self, map: &impl Walk) -> Result<(), Throwable> {
        if self.changes == map.changes() {
            return Ok(());
        }
        Err(Throwable::without_message(
            "java.util.ConcurrentModificationException",
        ))
    }
}
