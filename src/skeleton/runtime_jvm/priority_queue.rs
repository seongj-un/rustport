//! `java.util.PriorityQueue`.

use super::{Comparator, Object, Queue, Throwable, ToCollection};

/// Makes a `Queue<T>` whose head is the least element:
/// `PriorityQueue::new()`. A walk over it and its text show the JDK's heap.
pub struct PriorityQueue;

#[allow(clippy::new_ret_no_self)]
impl PriorityQueue {
    /// `new PriorityQueue<>()`: in natural order.
    pub fn new<T: Object>() -> Queue<T> {
        todo!()
    }

    /// `new PriorityQueue<>(capacity)`: `IllegalArgumentException` below 1.
    pub fn with_capacity<T: Object>(_capacity: i32) -> Result<Queue<T>, Throwable> {
        todo!()
    }

    /// `new PriorityQueue<>(by)`.
    pub fn with_comparator<T: Object>(_by: &Comparator<T>) -> Queue<T> {
        todo!()
    }

    /// `new PriorityQueue<>(capacity, by)`.
    pub fn with_capacity_and_comparator<T: Object>(
        _capacity: i32,
        _by: &Comparator<T>,
    ) -> Result<Queue<T>, Throwable> {
        todo!()
    }

    /// `new PriorityQueue<>(c)`: with the order of `c` when it is a sorted
    /// set or a priority queue, else natural.
    pub fn from<T: Object>(_c: &impl ToCollection<T>) -> Queue<T> {
        todo!()
    }
}
