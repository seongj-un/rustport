//! The iterators of lists.

use std::cell::Cell;

use super::exceptions::{concurrent_modification, illegal_state, no_such_element};
use super::list::Change;
use super::{Iterate, List, Object, OrThrow, Throwable, exceptions};

/// How the iterators of a kind of list do their checks. It shows when the
/// list was changed by other means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Manner {
    /// The end is where the next index is the size.
    Array,
    /// The end is where the next index is not less than the size, and
    /// `remove` looks for changes first.
    Linked,
    /// As `Array`, and at the end `next` is the exception of `get`, in
    /// another one.
    Abstract,
    /// As `Linked`, and `next` looks for the end first. The flag is whether
    /// `remove` looks for changes first.
    Part(bool),
}

/// The `ListIterator` of a list, forwards or from its end backwards.
pub(super) struct Walk<T: Object> {
    list: List<T>,
    back: bool,
    /// Whether it cannot change the list.
    pub(super) fixed: bool,
    /// The index before which it stands, and that of the element it gave.
    at: Cell<i32>,
    last: Cell<Option<i32>>,
    changes: Cell<u32>,
}

impl<T: Object> Walk<T> {
    pub(super) fn new(list: List<T>, back: bool) -> Walk<T> {
        let at = if back { list.0.length() } else { 0 };
        Walk {
            back,
            fixed: false,
            at: Cell::new(at),
            last: Cell::new(None),
            changes: Cell::new(list.0.changes()),
            list,
        }
    }

    fn check(&self) -> Result<(), Throwable> {
        if self.changes.get() != self.list.0.changes() {
            return Err(concurrent_modification());
        }
        Ok(())
    }

    /// The index of the first element that equals `x`, or -1.
    pub(super) fn find(&self, x: &T) -> i32 {
        while self.has_next() {
            if x.equals(&self.next().or_throw()) {
                return self.last.get().unwrap_or(-1);
            }
        }
        -1
    }

    /// `List.replaceAll` for the elements that are left.
    pub(super) fn replace_all(&self, change: &mut Change<'_, T>) -> Result<(), Throwable> {
        while self.has_next() {
            self.set(change(self.next()?)?)?;
        }
        Ok(())
    }

    /// `it.set(x)`, after a `next()`.
    pub(super) fn set(&self, x: T) -> Result<(), Throwable> {
        if self.fixed {
            exceptions::unsupported_operation();
        }
        let last = self.last.get().ok_or_else(illegal_state)?;
        self.check()?;
        self.list.0.set(last, x)?;
        Ok(())
    }
}

impl<T: Object> Iterate<T> for Walk<T> {
    fn has_next(&self) -> bool {
        let (at, size) = (self.at.get(), self.list.0.length());
        match (self.back, self.list.0.manner()) {
            (true, _) => at > 0,
            (false, Manner::Array | Manner::Abstract) => at != size,
            (false, _) => at < size,
        }
    }

    fn next(&self) -> Result<T, Throwable> {
        let end = match self.back {
            true => self.at.get() <= 0,
            false => self.at.get() >= self.list.0.length(),
        };
        if end && matches!(self.list.0.manner(), Manner::Part(_)) {
            return Err(no_such_element());
        }
        self.check()?;
        let last = self.at.get() - i32::from(self.back);
        if end {
            return Err(match self.list.0.get(last) {
                Err(e) if self.list.0.manner() == Manner::Abstract => {
                    Throwable::new("java.util.NoSuchElementException", e.to_jstring())
                }
                _ => no_such_element(),
            });
        }
        let x = match (self.list.0.get(last), self.list.0.manner()) {
            // The root has become shorter than the part.
            (Err(_), Manner::Part(_)) => return Err(no_such_element()),
            (x, _) => x?,
        };
        self.at.set(last + i32::from(!self.back));
        self.last.set(Some(last));
        Ok(x)
    }

    fn remove(&self) -> Result<(), Throwable> {
        if self.fixed {
            exceptions::unsupported_operation();
        }
        if let Manner::Linked | Manner::Part(true) = self.list.0.manner() {
            self.check()?;
        }
        let last = self.last.get().ok_or_else(illegal_state)?;
        self.check()?;
        self.list.0.take(last)?;
        self.at.set(last);
        self.last.set(None);
        self.changes.set(self.list.0.changes());
        Ok(())
    }
}
