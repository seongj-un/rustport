//! `java.util.ArrayList`, and the elements of a `LinkedList` and a `Stack`.

use std::rc::Rc;

use super::collection::CollectionOps;
use super::deque::DequeOps;
use super::list::{Change, ListOps};
use super::queue::QueueOps;
use super::{Comparator, Iterator, List, Object, Throwable, ToCollection};

/// Makes a `List<T>`: `ArrayList::new()`.
pub struct ArrayList;

#[allow(clippy::new_ret_no_self)]
impl ArrayList {
    /// `new ArrayList<>()`.
    pub fn new<T: Object>() -> List<T> {
        growing(Kind::Array, Vec::new())
    }

    /// `new ArrayList<>(capacity)`: `IllegalArgumentException` for a
    /// negative one.
    pub fn with_capacity<T: Object>(_capacity: i32) -> Result<List<T>, Throwable> {
        todo!()
    }

    /// `new ArrayList<>(c)`.
    pub fn from<T: Object>(c: &impl ToCollection<T>) -> List<T> {
        growing(Kind::Array, c.to_collection().0.to_vec())
    }
}

/// Which class a [`Growing`] list is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Array,
    Linked,
    /// `Stack` and `Vector`.
    Vector,
}

pub(super) fn growing<T: Object>(kind: Kind, elements: Vec<T>) -> List<T> {
    List(Rc::new(Growing::new(kind, elements)))
}

pub(super) struct Growing<T>(std::marker::PhantomData<T>);

impl<T> Growing<T> {
    pub(super) fn new(_kind: Kind, _elements: Vec<T>) -> Growing<T> {
        todo!()
    }
}

impl<T: Object> CollectionOps<T> for Growing<T> {
    fn class_name(&self) -> &'static str {
        todo!()
    }

    fn size(&self) -> i32 {
        todo!()
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        todo!()
    }
}

impl<T: Object> ListOps<T> for Growing<T> {
    fn get(&self, _index: i32) -> Result<T, Throwable> {
        todo!()
    }

    fn sort(self: Rc<Self>, _by: Option<&Comparator<T>>) {
        todo!()
    }

    fn replace_all(self: Rc<Self>, _change: &mut Change<'_, T>) -> Result<(), Throwable> {
        todo!()
    }

    fn sub_list(self: Rc<Self>, _from: i32, _to: i32) -> Result<List<T>, Throwable> {
        todo!()
    }

    fn changes(&self) -> u32 {
        todo!()
    }
}

impl<T: Object> QueueOps<T> for Growing<T> {
    fn poll(&self) -> Option<T> {
        todo!()
    }

    fn peek(&self) -> Option<T> {
        todo!()
    }
}

impl<T: Object> DequeOps<T> for Growing<T> {
    fn add_first(&self, _x: T) {
        todo!()
    }

    fn poll_last(&self) -> Option<T> {
        todo!()
    }

    fn peek_last(&self) -> Option<T> {
        todo!()
    }

    fn descending_iterator(self: Rc<Self>) -> Iterator<T> {
        todo!()
    }
}
