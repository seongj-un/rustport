//! `java.util.LinkedList`.

use std::rc::Rc;

use super::array_list::{Growing, Kind};
use super::collection::wider_handle;
use super::deque::{DequeOps, deque_methods};
use super::exceptions::no_such_element;
use super::{Deque, JString, List, Object, Queue, Throwable, ToCollection};

/// A `LinkedList<T>`: a [`List`] that is also a [`Deque`] and a [`Queue`]
/// (`list.clone().into()`).
#[derive(Clone)]
pub struct LinkedList<T: Object>(List<T>, Deque<T>);

wider_handle!(LinkedList => List, |held| held.is_class(&["java.util.LinkedList"]));

impl<T: Object> From<LinkedList<T>> for Deque<T> {
    fn from(list: LinkedList<T>) -> Deque<T> {
        list.1
    }
}

impl<T: Object> From<LinkedList<T>> for Queue<T> {
    fn from(list: LinkedList<T>) -> Queue<T> {
        list.1.into()
    }
}

impl<T: Object> LinkedList<T> {
    /// `new LinkedList<>()`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> LinkedList<T> {
        LinkedList::of(Vec::new())
    }

    /// `new LinkedList<>(c)`.
    pub fn from(c: &impl ToCollection<T>) -> LinkedList<T> {
        LinkedList::of(c.to_collection().0.to_vec())
    }

    fn of(elements: Vec<T>) -> LinkedList<T> {
        let list = Rc::new(Growing::new(Kind::Linked, elements));
        LinkedList(List(list.clone()), Deque(list))
    }

    fn ops(&self) -> &Rc<dyn DequeOps<T>> {
        &self.1.0
    }

    /// `list.offer(x)`: always `true`.
    pub fn offer(&self, x: T) -> bool {
        self.add(x)
    }

    /// `list.poll()`: takes the first; `None` for an empty list.
    pub fn poll(&self) -> Option<T> {
        self.1.poll()
    }

    /// `list.peek()`: the first; `None` for an empty list.
    pub fn peek(&self) -> Option<T> {
        self.1.peek()
    }

    /// `list.remove()`: takes the first, or `NoSuchElementException`.
    pub fn remove_head(&self) -> Result<T, Throwable> {
        self.1.remove_head()
    }

    /// `list.element()`: the first, or `NoSuchElementException`.
    pub fn element(&self) -> Result<T, Throwable> {
        self.1.element()
    }

    deque_methods!(ops);
}
