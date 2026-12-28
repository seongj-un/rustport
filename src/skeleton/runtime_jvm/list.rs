//! `java.util.List`.

use std::rc::Rc;

use super::collection::{CollectionOps, collection_handle};
use super::exceptions::unsupported_operation;
use super::sub_list::Reversed;
use super::{Collection, Comparator, Object, OrThrow, Throwable, ToCollection};

/// A `List<T>`, whatever made it: `ArrayList::new()`, `LinkedList::new()`,
/// [`List::of`], `subList`, `Arrays.asList` or an unmodifiable view. Copies
/// are the same list. Changing one that cannot be changed throws
/// `UnsupportedOperationException`.
///
/// An index outside the list is `IndexOutOfBoundsException`.
pub struct List<T: Object>(pub(super) Rc<dyn ListOps<T>>);

collection_handle!(List);

pub(super) type Change<'a, T> = dyn FnMut(T) -> Result<T, Throwable> + 'a;

/// What a kind of list does in its own way.
pub(super) trait ListOps<T: Object>: CollectionOps<T> {
    fn get(&self, index: i32) -> Result<T, Throwable>;

    fn set(&self, _index: i32, _x: T) -> Result<T, Throwable> {
        unsupported_operation()
    }

    fn insert(&self, _index: i32, _x: T) -> Result<(), Throwable> {
        unsupported_operation()
    }

    fn insert_all(&self, _index: i32, _other: &Collection<T>) -> Result<bool, Throwable> {
        unsupported_operation()
    }

    fn take(&self, _index: i32) -> Result<T, Throwable> {
        unsupported_operation()
    }

    fn index_of(self: Rc<Self>, x: &T) -> i32 {
        let mut elements = self.iterator().into_iter();
        elements.position(|y| x.equals(&y)).map_or(-1, |i| i as i32)
    }

    fn last_index_of(self: Rc<Self>, x: &T) -> i32 {
        let mut i = self.size() - 1;
        while i >= 0 && !x.equals(&self.get(i).or_throw()) {
            i -= 1;
        }
        i
    }

    fn sort(self: Rc<Self>, by: Option<&Comparator<T>>);

    fn replace_all(self: Rc<Self>, change: &mut Change<'_, T>) -> Result<(), Throwable>;

    fn sub_list(self: Rc<Self>, from: i32, to: i32) -> Result<List<T>, Throwable>;

    /// What an iterator or a sublist compares to see that the list was
    /// changed by other means.
    fn changes(&self) -> u32;
}

impl<T: Object> List<T> {
    /// `List.of(a, b)`: it cannot be changed and holds no `null`.
    pub fn of(elements: impl IntoIterator<Item = T>) -> List<T> {
        super::fixed_list::of(elements.into_iter().collect())
    }

    /// `List.copyOf(c)`: it cannot be changed and holds no `null`.
    pub fn copy_of(c: &impl ToCollection<T>) -> List<T> {
        super::fixed_list::copy_of(&c.to_collection())
    }

    /// `list.get(index)`.
    pub fn get(&self, index: i32) -> Result<T, Throwable> {
        self.0.get(index)
    }

    /// `list.get(index)`: [`get`](List::get) with the exception thrown.
    pub fn at(&self, index: i32) -> T {
        self.0.get(index).or_throw()
    }

    /// `list.set(index, x)`: the element that was there.
    pub fn set(&self, index: i32, x: T) -> Result<T, Throwable> {
        self.0.set(index, x)
    }

    /// `list.add(index, x)`.
    pub fn add_at(&self, index: i32, x: T) -> Result<(), Throwable> {
        self.0.insert(index, x)
    }

    /// `list.addAll(index, other)`.
    pub fn add_all_at(&self, index: i32, other: &impl ToCollection<T>) -> Result<bool, Throwable> {
        self.0.insert_all(index, &other.to_collection())
    }

    /// `list.remove(index)` for an `int`: the element that was there.
    pub fn remove_at(&self, index: i32) -> Result<T, Throwable> {
        self.0.take(index)
    }

    /// `list.indexOf(x)`: -1 without one.
    pub fn index_of(&self, x: &T) -> i32 {
        self.0.clone().index_of(x)
    }

    /// `list.lastIndexOf(x)`.
    pub fn last_index_of(&self, x: &T) -> i32 {
        self.0.clone().last_index_of(x)
    }

    /// `list.subList(from, to)`: a view, which changes this list.
    pub fn sub_list(&self, from: i32, to: i32) -> Result<List<T>, Throwable> {
        self.0.clone().sub_list(from, to)
    }

    /// `list.reversed()`: a view, which changes this list.
    pub fn reversed(&self) -> List<T> {
        List(Rc::new(Reversed(self.clone())))
    }

    /// `list.sort(by)`: stable, with the JDK's own steps, so a `by` that
    /// breaks its rules gives what it gives there.
    pub fn sort(&self, by: &Comparator<T>) {
        self.0.clone().sort(Some(by));
    }

    /// `list.sort(null)`: in natural order.
    pub fn sort_natural(&self) {
        self.0.clone().sort(None);
    }

    /// `list.replaceAll(change)`: `list.replace_all(|x| Ok(x + 1))?`.
    pub fn replace_all(
        &self,
        mut change: impl FnMut(T) -> Result<T, Throwable>,
    ) -> Result<(), Throwable> {
        self.0.clone().replace_all(&mut change)
    }

    /// `list.getFirst()`: `NoSuchElementException` for an empty list.
    pub fn get_first(&self) -> Result<T, Throwable> {
        self.not_empty()?;
        self.0.get(0)
    }

    /// `list.getLast()`.
    pub fn get_last(&self) -> Result<T, Throwable> {
        self.not_empty()?;
        self.0.get(self.size() - 1)
    }

    /// `list.removeFirst()`.
    pub fn remove_first(&self) -> Result<T, Throwable> {
        self.not_empty()?;
        self.0.take(0)
    }

    /// `list.removeLast()`.
    pub fn remove_last(&self) -> Result<T, Throwable> {
        self.not_empty()?;
        self.0.take(self.size() - 1)
    }

    /// `list.addFirst(x)`.
    pub fn add_first(&self, x: T) {
        self.0.insert(0, x).or_throw();
    }

    /// `list.addLast(x)`.
    pub fn add_last(&self, x: T) {
        self.add(x);
    }

    fn not_empty(&self) -> Result<(), Throwable> {
        if self.is_empty() {
            return Err(super::exceptions::no_such_element());
        }
        Ok(())
    }
}
