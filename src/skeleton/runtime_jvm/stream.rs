//! `java.util.stream.Stream`.

use super::exceptions::null_pointer;
use super::fixed_list::{Fixed, fixed};
use super::map::not_null;
use super::pipeline::Pipe;
use super::stages::stream_handle;
use super::{Comparator, DoubleStream, IntStream, List, LongStream, Object, Optional, Throwable};

/// A `Stream<T>`. The closures of its operations may borrow what is around
/// them for as long as `'a`: a parameter is a `&Stream<'_, T>`, and what is
/// kept in a field or given back is a `Stream<'static, T>`, whose closures
/// `move` what they use into themselves.
///
/// Nothing runs before the last operation, which gives a `Result`: an
/// exception of a closure comes out there. One element goes through all
/// operations before the next one is looked at. Copies are the same stream,
/// and a stream is used once: `IllegalStateException`, thrown by an
/// operation and in the `Result` of the last one.
pub struct Stream<'a, T: Object>(pub(super) Pipe<'a, T>);

stream_handle!(Stream, [T], T, T::null());

impl<'a, T: Object> Stream<'a, T> {
    /// `s.map(change)`: `s.map(|x| Ok(x.name()))`. When `change` may give
    /// `null`, the elements are `Option`s.
    pub fn map<U: Object>(
        &self,
        change: impl FnMut(T) -> Result<U, Throwable> + 'a,
    ) -> Stream<'a, U> {
        Stream(self.0.map(change))
    }

    /// `s.mapToInt(change)`.
    pub fn map_to_int(
        &self,
        change: impl FnMut(T) -> Result<i32, Throwable> + 'a,
    ) -> IntStream<'a> {
        IntStream(self.0.map(change))
    }

    /// `s.mapToLong(change)`.
    pub fn map_to_long(
        &self,
        change: impl FnMut(T) -> Result<i64, Throwable> + 'a,
    ) -> LongStream<'a> {
        LongStream(self.0.map(change))
    }

    /// `s.mapToDouble(change)`.
    pub fn map_to_double(
        &self,
        change: impl FnMut(T) -> Result<f64, Throwable> + 'a,
    ) -> DoubleStream<'a> {
        DoubleStream(self.0.map(change))
    }

    /// `s.flatMap(change)`: the elements of all the streams `change` gives.
    pub fn flat_map<U: Object>(
        &self,
        mut change: impl FnMut(T) -> Result<Stream<'a, U>, Throwable> + 'a,
    ) -> Stream<'a, U> {
        Stream(self.0.flat_map(move |x| Ok(change(x)?.0)))
    }

    /// `s.distinct()`: the first of those that are equal.
    pub fn distinct(&self) -> Stream<'a, T> {
        Stream(self.0.distinct())
    }

    /// `s.sorted(by)`: stable.
    pub fn sorted_by(&self, by: &Comparator<T>) -> Stream<'a, T> {
        Stream(self.0.sorted(Some(by)))
    }

    /// `s.toList()`: it cannot be changed, and may hold `null`.
    pub fn to_list(&self) -> Result<List<T>, Throwable> {
        Ok(fixed(Fixed::Streamed, self.0.to_vec()?))
    }

    /// `s.reduce(op)`: empty without elements.
    pub fn reduce_all(
        &self,
        op: impl FnMut(T, T) -> Result<T, Throwable>,
    ) -> Result<Optional<T>, Throwable> {
        self.0.reduce(op).map(found)
    }

    /// `s.reduce(first, op, combine)`, which has no use for `combine`.
    pub fn fold<U>(
        &self,
        first: U,
        op: impl FnMut(U, T) -> Result<U, Throwable>,
    ) -> Result<U, Throwable> {
        self.0.fold(first, op)
    }

    /// `s.findFirst()`.
    pub fn find_first(&self) -> Result<Optional<T>, Throwable> {
        self.0.first().map(found)
    }

    /// `s.findAny()`: the first one too.
    pub fn find_any(&self) -> Result<Optional<T>, Throwable> {
        self.find_first()
    }

    /// `s.max(by)`: the first of the greatest.
    pub fn max(&self, by: &Comparator<T>) -> Result<Optional<T>, Throwable> {
        self.0.best(by, |order| order >= 0).map(found)
    }

    /// `s.min(by)`: the first of the least.
    pub fn min(&self, by: &Comparator<T>) -> Result<Optional<T>, Throwable> {
        self.0.best(by, |order| order <= 0).map(found)
    }
}

/// `Optional.of(x)` for an element: `NullPointerException`, thrown, when it
/// is `null`.
fn found<T: Object>(x: Option<T>) -> Optional<T> {
    if x.as_ref().is_some_and(Object::is_null) {
        null_pointer();
    }
    Optional::of_nullable(not_null(x))
}
