//! The red-black trees of the JDK, without what hangs on them: a `TreeMap`
//! is one, and a bin of a `HashMap` with many entries is. Their shape shows
//! in the order of a walk, and in which keys are compared.

use std::cell::RefCell;

/// No node. The nodes are counted from 1.
pub(super) const NONE: u32 = 0;

/// A side of a node; `1 - side` is the one across from it.
pub(super) const LEFT: usize = 0;
pub(super) const RIGHT: usize = 1;

#[derive(Clone, Copy, Default)]
struct Branch {
    red: bool,
    parent: u32,
    /// Left and right.
    children: [u32; 2],
}

/// Where each node is, by its number.
#[derive(Default)]
pub(super) struct RedBlack(RefCell<Vec<Branch>>);

impl RedBlack {
    /// Takes the nodes of `other`.
    pub(super) fn become_that_of(&self, other: &RedBlack) {
        self.0.replace(other.0.take());
    }

    fn branch(&self, at: u32) -> Branch {
        self.0.borrow()[at as usize]
    }

    fn change(&self, at: u32, change: impl FnOnce(&mut Branch)) {
        change(&mut self.0.borrow_mut()[at as usize]);
    }

    fn set_red(&self, at: u32, red: bool) {
        self.change(at, |b| b.red = red);
    }

    /// Makes `at` a tree of its own.
    pub(super) fn plant(&self, at: u32) {
        let mut branches = self.0.borrow_mut();
        if branches.len() <= at as usize {
            branches.resize(at as usize + 1, Branch::default());
        }
        branches[at as usize] = Branch::default();
    }

    pub(super) fn parent(&self, at: u32) -> u32 {
        self.branch(at).parent
    }

    pub(super) fn child(&self, at: u32, side: usize) -> u32 {
        self.branch(at).children[side]
    }

    pub(super) fn has_two_children(&self, at: u32) -> bool {
        self.child(at, LEFT) != NONE && self.child(at, RIGHT) != NONE
    }

    /// Whether there is a node and it is red.
    fn is_red(&self, at: u32) -> bool {
        at != NONE && self.branch(at).red
    }

    pub(super) fn root(&self, mut at: u32) -> u32 {
        while self.parent(at) != NONE {
            at = self.parent(at);
        }
        at
    }

    /// The first node of a tree or, for the right side, the last.
    pub(super) fn end(&self, root: u32, side: usize) -> u32 {
        let mut at = root;
        while at != NONE && self.child(at, side) != NONE {
            at = self.child(at, side);
        }
        at
    }

    /// The node after `at` or, for the left side, the one before it.
    pub(super) fn beside(&self, mut at: u32, side: usize) -> u32 {
        let below = self.child(at, side);
        if below != NONE {
            return self.end(below, 1 - side);
        }
        loop {
            let parent = self.parent(at);
            if parent == NONE || self.child(parent, side) != at {
                return parent;
            }
            at = parent;
        }
    }

    /// Puts `new` in the place of `old` below the parent of `old`.
    fn replace_child(&self, parent: u32, old: u32, new: u32) {
        if parent != NONE {
            let side = usize::from(self.child(parent, RIGHT) == old);
            self.change(parent, |b| b.children[side] = new);
        }
        if new != NONE {
            self.change(new, |b| b.parent = parent);
        }
    }

    /// Moves `at` down to `side`; its child across comes up.
    fn rotate(&self, at: u32, side: usize) {
        let up = self.child(at, 1 - side);
        let inner = self.child(up, side);
        self.replace_child(self.parent(at), at, up);
        self.change(at, |b| b.children[1 - side] = inner);
        if inner != NONE {
            self.change(inner, |b| b.parent = at);
        }
        self.change(up, |b| b.children[side] = at);
        self.change(at, |b| b.parent = up);
    }

    /// Puts two trees below `at`, which is red or not: a tree that is made
    /// all at once.
    pub(super) fn join(&self, at: u32, children: [u32; 2], red: bool) {
        self.change(at, |b| (b.children, b.red) = (children, red));
        for child in children.into_iter().filter(|child| *child != NONE) {
            self.change(child, |b| b.parent = at);
        }
    }

    /// Adds a leaf and restores the colors; the root of the tree.
    pub(super) fn attach(&self, new: u32, parent: u32, side: usize) -> u32 {
        self.change(parent, |b| b.children[side] = new);
        self.change(new, |b| (b.parent, b.red) = (parent, true));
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
            self.set_red(above, true);
            if self.is_red(uncle) {
                self.set_red(uncle, false);
                self.set_red(parent, false);
                at = above;
                continue;
            }
            let mut top = parent;
            if self.child(parent, 1 - side) == at {
                self.rotate(parent, side);
                top = at;
            }
            self.set_red(top, false);
            self.rotate(above, 1 - side);
            break;
        }
        let root = self.root(at);
        self.set_red(root, false);
        root
    }

    /// Takes a node with at most one child out and restores the colors.
    pub(super) fn detach(&self, at: u32) {
        let only = self.child(at, LEFT).max(self.child(at, RIGHT));
        let was_red = self.branch(at).red;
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

    /// Swaps the places and colors of a node and one below it.
    pub(super) fn swap_places(&self, upper: u32, lower: u32) {
        let (a, b) = (self.branch(upper), self.branch(lower));
        self.replace_child(a.parent, upper, lower);
        let other = |at: u32| if at == lower { upper } else { at };
        let children = a.children.map(other);
        self.change(lower, |x| (x.red, x.children) = (a.red, children));
        self.change(upper, |x| (x.red, x.children) = (b.red, b.children));
        if b.parent != upper {
            self.replace_child(b.parent, lower, upper);
        }
        for (parent, children) in [(lower, children), (upper, b.children)] {
            for child in children {
                if child != NONE {
                    self.change(child, |x| x.parent = parent);
                }
            }
        }
    }

    /// The paths through `at` have one black node too few. So there is
    /// always one across from it.
    fn restore_black(&self, mut at: u32) {
        while self.parent(at) != NONE && !self.is_red(at) {
            let parent = self.parent(at);
            let side = usize::from(self.child(parent, RIGHT) == at);
            let mut across = self.child(parent, 1 - side);
            if self.is_red(across) {
                self.set_red(across, false);
                self.set_red(parent, true);
                self.rotate(parent, side);
                across = self.child(parent, 1 - side);
            }
            let (near, far) = (self.child(across, side), self.child(across, 1 - side));
            if !self.is_red(near) && !self.is_red(far) {
                self.set_red(across, true);
                at = parent;
                continue;
            }
            if !self.is_red(far) {
                self.set_red(near, false);
                self.set_red(across, true);
                self.rotate(across, 1 - side);
                across = near;
            }
            self.set_red(across, self.is_red(parent));
            let far = self.child(across, 1 - side);
            if far != NONE {
                self.set_red(far, false);
            }
            self.set_red(parent, false);
            self.rotate(parent, side);
            return;
        }
        self.set_red(at, false);
    }
}
