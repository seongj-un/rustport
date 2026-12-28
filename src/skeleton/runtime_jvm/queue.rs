//! `java.util.Queue`.

use std::rc::Rc;

use super::collection::{CollectionOps, collection_handle};
use super::exceptions::no_such_element;
use super::{Object, Throwable};

/// A `Queue<T>`: `PriorityQueue::new()`, or a [`Deque`](super::Deque) or
/// `LinkedList` with `.into()`. Copies are the same queue.
pub struct Queue<T: Object>(pub(super) Rc<dyn QueueOps<T>>);

collection_handle!(Queue);

/// What a kind of queue does in its own way.
pub(super) trait QueueOps<T: Object>: CollectionOps<T> {
    fn poll(&self) -> Option<T>;

    fn peek(&self) -> Option<T>;
}

/// The methods a [`Queue`] and a [`Deque`](super::Deque) share.
macro_rules! queue_methods {
    () => {
        /// `q.offer(x)`: always `true`.
        pub fn offer(&self, x: T) -> bool {
            self.add(x)
        }

        /// `q.poll()`: takes the head; `None` for an empty queue.
        pub fn poll(&self) -> Option<T> {
            self.0.poll()
        }

        /// `q.peek()`: the head; `None` for an empty queue.
        pub fn peek(&self) -> Option<T> {
            self.0.peek()
        }

        /// `q.remove()`: takes the head, or `NoSuchElementException`.
        pub fn remove_head(&self) -> Result<T, Throwable> {
            self.0.poll().ok_or_else(no_such_element)
        }

        /// `q.element()`: the head, or `NoSuchElementException`.
        pub fn element(&self) -> Result<T, Throwable> {
            self.0.peek().ok_or_else(no_such_element)
        }
    };
}
pub(super) use queue_methods;

impl<T: Object> Queue<T> {
    queue_methods!();
}
