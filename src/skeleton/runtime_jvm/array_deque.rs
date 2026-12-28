//! `java.util.ArrayDeque`.

use super::{Deque, Object, ToCollection};

/// Makes a `Deque<T>`: `ArrayDeque::new()`. It holds no `null`.
pub struct ArrayDeque;

#[allow(clippy::new_ret_no_self)]
impl ArrayDeque {
    /// `new ArrayDeque<>()`.
    pub fn new<T: Object>() -> Deque<T> {
        todo!()
    }

    /// `new ArrayDeque<>(elements)`: room for so many.
    pub fn with_capacity<T: Object>(_elements: i32) -> Deque<T> {
        todo!()
    }

    /// `new ArrayDeque<>(c)`.
    pub fn from<T: Object>(_c: &impl ToCollection<T>) -> Deque<T> {
        todo!()
    }
}
