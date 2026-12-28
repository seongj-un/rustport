//! `java.util.Stack`.

use std::rc::Rc;

use super::array_list::{Growing, Kind};
use super::collection::wider_handle;
use super::{JString, List, Object, Throwable};

/// A `Stack<T>`: a [`List`] whose last element is the top.
#[derive(Clone)]
pub struct Stack<T: Object>(List<T>);

wider_handle!(Stack => List, |held| held.is_class(&["java.util.Stack"]));

fn empty_stack() -> Throwable {
    Throwable::without_message("java.util.EmptyStackException")
}

impl<T: Object> Stack<T> {
    /// `new Stack<>()`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Stack<T> {
        Stack(List(Rc::new(Growing::new(Kind::Vector, Vec::new()))))
    }

    /// `stack.push(x)`. (Java's gives `x` back.)
    pub fn push(&self, x: T) {
        self.0.add(x);
    }

    /// `stack.pop()`: `EmptyStackException` for an empty stack.
    pub fn pop(&self) -> Result<T, Throwable> {
        self.0.remove_last().map_err(|_| empty_stack())
    }

    /// `stack.peek()`: the top, or `EmptyStackException`.
    pub fn peek(&self) -> Result<T, Throwable> {
        self.0.get_last().map_err(|_| empty_stack())
    }

    /// `stack.empty()`.
    pub fn empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `stack.search(x)`: 1 for the top, -1 without one.
    pub fn search(&self, x: &T) -> i32 {
        match self.0.last_index_of(x) {
            -1 => -1,
            i => self.0.size() - i,
        }
    }
}
