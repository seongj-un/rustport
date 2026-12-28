//! `java.util.Deque`.

use std::rc::Rc;

use super::collection::collection_handle;
use super::exceptions::no_such_element;
use super::queue::{QueueOps, queue_methods};
use super::{Object, Queue, Throwable};

/// A `Deque<T>`: `ArrayDeque::new()`, or a `LinkedList` with `.into()`.
/// Copies are the same deque. As a queue its head is the first element, and
/// as a stack (`push`, `pop`, `peek`) its top is.
pub struct Deque<T: Object>(pub(super) Rc<dyn DequeOps<T>>);

collection_handle!(Deque);

impl<T: Object> From<Deque<T>> for Queue<T> {
    fn from(deque: Deque<T>) -> Queue<T> {
        Queue(deque.0)
    }
}

/// What a kind of deque does in its own way. `add`, `poll` and `peek` are
/// those of the queue: at the end, and at the front twice.
pub(super) trait DequeOps<T: Object>: QueueOps<T> {
    fn add_first(&self, x: T);

    fn poll_last(&self) -> Option<T>;

    fn peek_last(&self) -> Option<T>;

    fn descending_iterator(self: Rc<Self>) -> super::Iterator<T>;
}

/// The methods a [`Deque`] and a `LinkedList` have besides those of a queue;
/// `self.0` is the deque.
macro_rules! deque_methods {
    ($ops:ident) => {
        /// `d.push(x)`: at the front.
        pub fn push(&self, x: T) {
            self.$ops().add_first(x);
        }

        /// `d.pop()`: takes the first, or `NoSuchElementException`.
        pub fn pop(&self) -> Result<T, Throwable> {
            self.$ops().poll().ok_or_else(no_such_element)
        }

        /// `d.addFirst(x)`.
        pub fn add_first(&self, x: T) {
            self.$ops().add_first(x);
        }

        /// `d.addLast(x)`.
        pub fn add_last(&self, x: T) {
            self.add(x);
        }

        /// `d.offerFirst(x)`: always `true`.
        pub fn offer_first(&self, x: T) -> bool {
            self.$ops().add_first(x);
            true
        }

        /// `d.offerLast(x)`: always `true`.
        pub fn offer_last(&self, x: T) -> bool {
            self.add(x)
        }

        /// `d.pollFirst()`: takes the first; `None` for an empty deque.
        pub fn poll_first(&self) -> Option<T> {
            self.$ops().poll()
        }

        /// `d.pollLast()`: takes the last; `None` for an empty deque.
        pub fn poll_last(&self) -> Option<T> {
            self.$ops().poll_last()
        }

        /// `d.peekFirst()`: `None` for an empty deque.
        pub fn peek_first(&self) -> Option<T> {
            self.$ops().peek()
        }

        /// `d.peekLast()`: `None` for an empty deque.
        pub fn peek_last(&self) -> Option<T> {
            self.$ops().peek_last()
        }

        /// `d.removeFirst()`: takes the first, or `NoSuchElementException`.
        pub fn remove_first(&self) -> Result<T, Throwable> {
            self.$ops().poll().ok_or_else(no_such_element)
        }

        /// `d.removeLast()`: takes the last, or `NoSuchElementException`.
        pub fn remove_last(&self) -> Result<T, Throwable> {
            self.$ops().poll_last().ok_or_else(no_such_element)
        }

        /// `d.getFirst()`: `NoSuchElementException` for an empty deque.
        pub fn get_first(&self) -> Result<T, Throwable> {
            self.$ops().peek().ok_or_else(no_such_element)
        }

        /// `d.getLast()`: `NoSuchElementException` for an empty deque.
        pub fn get_last(&self) -> Result<T, Throwable> {
            self.$ops().peek_last().ok_or_else(no_such_element)
        }

        /// `d.descendingIterator()`: from the last to the first.
        pub fn descending_iterator(&self) -> super::Iterator<T> {
            self.$ops().clone().descending_iterator()
        }
    };
}
pub(super) use deque_methods;

impl<T: Object> Deque<T> {
    queue_methods!();
    deque_methods!(ops);

    fn ops(&self) -> &Rc<dyn DequeOps<T>> {
        &self.0
    }
}
