//! The arrays a growing collection has left behind.

use std::cell::{Cell, RefCell};

/// Counts the arrays a collection of the JDK would have had. A method that
/// calls a closure goes on with the array it started with, also when the
/// closure adds so much that the collection gets a longer one. So while such
/// a method is at work, what the old array held is kept.
pub(super) struct PastArrays<A> {
    now: Cell<u32>,
    at_work: Cell<u32>,
    past: RefCell<Vec<(u32, A)>>,
}

impl<A> Default for PastArrays<A> {
    fn default() -> PastArrays<A> {
        PastArrays {
            now: Cell::new(0),
            at_work: Cell::new(0),
            past: RefCell::new(Vec::new()),
        }
    }
}

impl<A> PastArrays<A> {
    /// A longer array takes the place of the one with what `old` gives.
    pub(super) fn replaced(&self, old: impl FnOnce() -> A) {
        if self.at_work.get() > 0 {
            let past = (self.now.get(), old());
            self.past.borrow_mut().push(past);
        }
        self.now.set(self.now.get().wrapping_add(1));
    }

    /// A method starts to work with the array there is.
    pub(super) fn work(&self) -> Work<'_, A> {
        self.at_work.set(self.at_work.get() + 1);
        Work {
            arrays: self,
            array: self.now.get(),
        }
    }
}

/// A method at work with an array.
pub(super) struct Work<'a, A> {
    arrays: &'a PastArrays<A>,
    array: u32,
}

impl<A> Work<'_, A> {
    /// Whether the collection still has the array.
    pub(super) fn is_current(&self) -> bool {
        self.array == self.arrays.now.get()
    }

    /// Looks at the array when the collection has a longer one by now.
    pub(super) fn past<R>(&self, look: impl FnOnce(&A) -> R) -> Option<R> {
        let past = self.arrays.past.borrow();
        let mut arrays = past.iter().filter(|(array, _)| *array == self.array);
        arrays.next().map(|(_, array)| look(array))
    }
}

impl<A> Drop for Work<'_, A> {
    fn drop(&mut self) {
        let at_work = self.arrays.at_work.get() - 1;
        self.arrays.at_work.set(at_work);
        if at_work == 0 {
            self.arrays.past.take();
        }
    }
}
