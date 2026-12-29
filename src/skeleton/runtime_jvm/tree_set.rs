//! `java.util.TreeSet`, and `SortedSet` and `NavigableSet`.

use std::any::TypeId;
use std::rc::Rc;

use super::collection::wider_handle;
use super::erased::Family;
use super::exceptions::no_such_element;
use super::red_black::{LEFT, RIGHT};
use super::set::SetOf;
use super::sorted_set::{SortedKeys, SortedSetOps};
use super::sub_map::{Bound, SortedOps};
use super::tree::Tree;
use super::{Comparator, Iterator, JString, Object, OrThrow, Set, Throwable, ToCollection};

/// A `TreeSet<T>` or a view of one (`headSet`, `descendingSet`): a [`Set`]
/// in the order of its elements. They are compared, never asked for
/// `equals`.
#[derive(Clone)]
pub struct TreeSet<T: Object>(pub(super) Set<T>, Rc<dyn SortedSetOps<T>>);

wider_handle!(TreeSet => Set, |held| held.family() == Family::Set && held.is_sorted());

impl<T: Object> TreeSet<T> {
    /// `new TreeSet<>()`: in natural order.
    #[allow(clippy::new_without_default)]
    pub fn new() -> TreeSet<T> {
        TreeSet::ordered(None)
    }

    /// `new TreeSet<>(by)`.
    pub fn with_comparator(by: &Comparator<T>) -> TreeSet<T> {
        TreeSet::ordered(Some(by.clone()))
    }

    /// `new TreeSet<>(c)`: with the order of `c` when its type is
    /// `TreeSet`, else natural.
    pub fn from<C: ToCollection<T> + 'static>(c: &C) -> TreeSet<T> {
        let all = c.to_collection();
        let is_sorted = TypeId::of::<C>() == TypeId::of::<TreeSet<T>>();
        let order = all.0.clone().order().filter(|_| is_sorted);
        let copy = TreeSet::ordered(order.flatten());
        copy.add_all(&all);
        copy
    }

    fn ordered(by: Option<Comparator<T>>) -> TreeSet<T> {
        let tree: Rc<dyn SortedOps<T, ()>> = Rc::new(Tree::new(by));
        let keys = SortedKeys::new(tree, |tree| Rc::new(SetOf::new("java.util.TreeSet", tree)));
        TreeSet::over(Rc::new(keys))
    }

    pub(super) fn over(ops: Rc<dyn SortedSetOps<T>>) -> TreeSet<T> {
        TreeSet(ops.set(), ops)
    }

    pub(super) fn ops(&self) -> &Rc<dyn SortedSetOps<T>> {
        &self.1
    }

    fn part(&self, from: Bound<T>, to: Bound<T>) -> Result<TreeSet<T>, Throwable> {
        self.1.part(from, to).map(TreeSet::over)
    }

    /// `set.first()`: `NoSuchElementException` for an empty set.
    pub fn first(&self) -> Result<T, Throwable> {
        self.1.end(LEFT).ok_or_else(no_such_element)
    }

    /// `set.last()`.
    pub fn last(&self) -> Result<T, Throwable> {
        self.1.end(RIGHT).ok_or_else(no_such_element)
    }

    /// `set.floor(x)`: the last one up to `x`.
    pub fn floor(&self, x: &T) -> Option<T> {
        self.1.near(x, LEFT, true)
    }

    /// `set.ceiling(x)`: the first one from `x` on.
    pub fn ceiling(&self, x: &T) -> Option<T> {
        self.1.near(x, RIGHT, true)
    }

    /// `set.higher(x)`: the first one after `x`.
    pub fn higher(&self, x: &T) -> Option<T> {
        self.1.near(x, RIGHT, false)
    }

    /// `set.lower(x)`: the last one before `x`.
    pub fn lower(&self, x: &T) -> Option<T> {
        self.1.near(x, LEFT, false)
    }

    /// `set.pollFirst()`: takes it out.
    pub fn poll_first(&self) -> Option<T> {
        self.1.poll(LEFT)
    }

    /// `set.pollLast()`: takes it out.
    pub fn poll_last(&self) -> Option<T> {
        self.1.poll(RIGHT)
    }

    /// `set.descendingSet()`: a view in the other order.
    pub fn descending_set(&self) -> TreeSet<T> {
        TreeSet::over(self.1.turned())
    }

    /// `set.descendingIterator()`.
    pub fn descending_iterator(&self) -> Iterator<T> {
        self.descending_set().iterator()
    }

    /// `set.headSet(to)`: a view of the elements before `to`.
    pub fn head_set(&self, to: &T) -> TreeSet<T> {
        self.head_set_to(to, false)
    }

    /// `set.headSet(to, inclusive)`. In a set that is a part itself, `to`
    /// must be in it, else it is an `IllegalArgumentException`, thrown.
    pub fn head_set_to(&self, to: &T, inclusive: bool) -> TreeSet<T> {
        self.part(None, Some((to.clone(), inclusive))).or_throw()
    }

    /// `set.tailSet(from)`: a view of the elements from `from` on.
    pub fn tail_set(&self, from: &T) -> TreeSet<T> {
        self.tail_set_from(from, true)
    }

    /// `set.tailSet(from, inclusive)`.
    pub fn tail_set_from(&self, from: &T, inclusive: bool) -> TreeSet<T> {
        self.part(Some((from.clone(), inclusive)), None).or_throw()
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
        from: &T,
        from_inclusive: bool,
        to: &T,
        to_inclusive: bool,
    ) -> Result<TreeSet<T>, Throwable> {
        let from = Some((from.clone(), from_inclusive));
        self.part(from, Some((to.clone(), to_inclusive)))
    }
}
