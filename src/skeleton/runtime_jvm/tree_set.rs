//! `java.util.TreeSet`, and `SortedSet` and `NavigableSet`.

use super::collection::wider_handle;
use super::{Comparator, Iterator, JString, Object, Set, Throwable, ToCollection};

/// A `TreeSet<T>` or a view of one (`headSet`, `descendingSet`): a [`Set`]
/// in the order of its elements. They are compared, never asked for
/// `equals`.
#[derive(Clone)]
pub struct TreeSet<T: Object>(Set<T>);

wider_handle!(TreeSet => Set);

impl<T: Object> TreeSet<T> {
    /// `new TreeSet<>()`: in natural order.
    #[allow(clippy::new_without_default)]
    pub fn new() -> TreeSet<T> {
        todo!()
    }

    /// `new TreeSet<>(by)`.
    pub fn with_comparator(_by: &Comparator<T>) -> TreeSet<T> {
        todo!()
    }

    /// `new TreeSet<>(c)`: with the order of `c` when that is a `TreeSet`,
    /// else natural.
    pub fn from(_c: &impl ToCollection<T>) -> TreeSet<T> {
        todo!()
    }

    /// `set.first()`: `NoSuchElementException` for an empty set.
    pub fn first(&self) -> Result<T, Throwable> {
        todo!()
    }

    /// `set.last()`.
    pub fn last(&self) -> Result<T, Throwable> {
        todo!()
    }

    /// `set.floor(x)`: the last one up to `x`.
    pub fn floor(&self, _x: &T) -> Option<T> {
        todo!()
    }

    /// `set.ceiling(x)`: the first one from `x` on.
    pub fn ceiling(&self, _x: &T) -> Option<T> {
        todo!()
    }

    /// `set.higher(x)`: the first one after `x`.
    pub fn higher(&self, _x: &T) -> Option<T> {
        todo!()
    }

    /// `set.lower(x)`: the last one before `x`.
    pub fn lower(&self, _x: &T) -> Option<T> {
        todo!()
    }

    /// `set.pollFirst()`: takes it out.
    pub fn poll_first(&self) -> Option<T> {
        todo!()
    }

    /// `set.pollLast()`: takes it out.
    pub fn poll_last(&self) -> Option<T> {
        todo!()
    }

    /// `set.descendingSet()`: a view in the other order.
    pub fn descending_set(&self) -> TreeSet<T> {
        todo!()
    }

    /// `set.descendingIterator()`.
    pub fn descending_iterator(&self) -> Iterator<T> {
        self.descending_set().iterator()
    }

    /// `set.headSet(to)`: a view of the elements before `to`.
    pub fn head_set(&self, to: &T) -> TreeSet<T> {
        self.head_set_to(to, false)
    }

    /// `set.headSet(to, inclusive)`.
    pub fn head_set_to(&self, _to: &T, _inclusive: bool) -> TreeSet<T> {
        todo!()
    }

    /// `set.tailSet(from)`: a view of the elements from `from` on.
    pub fn tail_set(&self, from: &T) -> TreeSet<T> {
        self.tail_set_from(from, true)
    }

    /// `set.tailSet(from, inclusive)`.
    pub fn tail_set_from(&self, _from: &T, _inclusive: bool) -> TreeSet<T> {
        todo!()
    }

    /// `set.subSet(from, to)`: a view of the elements from `from` up to but
    /// not including `to`; `IllegalArgumentException` when `from` is after
    /// `to`.
    pub fn sub_set(&self, from: &T, to: &T) -> Result<TreeSet<T>, Throwable> {
        self.sub_set_between(from, true, to, false)
    }

    /// `set.subSet(from, fromInclusive, to, toInclusive)`.
    pub fn sub_set_between(
        &self,
        _from: &T,
        _from_inclusive: bool,
        _to: &T,
        _to_inclusive: bool,
    ) -> Result<TreeSet<T>, Throwable> {
        todo!()
    }
}
