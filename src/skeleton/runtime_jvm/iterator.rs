//! `java.util.Iterator` and `java.lang.Iterable`.

use std::fmt;
use std::rc::Rc;

use super::object::identity_methods;
use super::{JString, Object, OrThrow, Throwable, identity_text};

/// What a class of the program that is an `Iterator<T>` implements;
/// [`Iterator::new`] makes the iterator of it.
pub trait Iterate<T> {
    /// `it.hasNext()`.
    fn has_next(&self) -> bool;

    /// `it.next()`.
    fn next(&self) -> Result<T, Throwable>;

    /// `it.remove()`: `UnsupportedOperationException: remove` for a class
    /// that does not write it.
    fn remove(&self) -> Result<(), Throwable> {
        Err(Throwable::new(
            "java.lang.UnsupportedOperationException",
            "remove",
        ))
    }
}

/// What a class of the program that is `Iterable<T>` implements: `for (T x :
/// c)` is `for x in c.iterator()`.
pub trait Iterable<T> {
    /// `c.iterator()`.
    fn iterator(&self) -> Iterator<T>;

    /// `c.forEach(action)`.
    fn for_each(&self, mut action: impl FnMut(T) -> Result<(), Throwable>) -> Result<(), Throwable>
    where
        Self: Sized,
    {
        let it = self.iterator();
        while it.has_next() {
            action(it.next()?)?;
        }
        Ok(())
    }
}

/// A Java `Iterator<T>`. Copies are the same iterator. In a `for` loop it
/// gives the elements that are left, and what `next()` throws is thrown.
pub struct Iterator<T>(Rc<dyn Iterate<T>>);

impl<T> Clone for Iterator<T> {
    fn clone(&self) -> Iterator<T> {
        Iterator(self.0.clone())
    }
}

impl<T> Iterator<T> {
    /// The iterator that `it` is.
    pub fn new(it: impl Iterate<T> + 'static) -> Iterator<T> {
        Iterator(Rc::new(it))
    }

    /// `it.hasNext()`.
    pub fn has_next(&self) -> bool {
        self.0.has_next()
    }

    /// `it.next()`: `NoSuchElementException` at the end, and
    /// `ConcurrentModificationException` when the collection was changed by
    /// other means than this iterator.
    pub fn next(&self) -> Result<T, Throwable> {
        self.0.next()
    }

    /// `it.remove()`: `IllegalStateException` without a `next()` before it.
    pub fn remove(&self) -> Result<(), Throwable> {
        self.0.remove()
    }

    /// `it == other`: the same iterator.
    pub fn same(&self, other: &Iterator<T>) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }
}

/// The elements of a `for` loop over an [`Iterator`] or a collection.
pub struct Elements<T>(Iterator<T>);

impl<T> std::iter::Iterator for Elements<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        self.0.has_next().then(|| self.0.next().or_throw())
    }
}

impl<T> IntoIterator for Iterator<T> {
    type Item = T;
    type IntoIter = Elements<T>;

    fn into_iter(self) -> Elements<T> {
        Elements(self)
    }
}

impl<T> IntoIterator for &Iterator<T> {
    type Item = T;
    type IntoIter = Elements<T>;

    fn into_iter(self) -> Elements<T> {
        Elements(self.clone())
    }
}

/// An iterator equals only itself.
impl<T: 'static> Object for Iterator<T> {
    identity_methods!("java.util.Iterator");

    fn to_jstring(&self) -> JString {
        identity_text(self.class_name())
    }
}

impl<T> fmt::Debug for Iterator<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Iterator")
    }
}
