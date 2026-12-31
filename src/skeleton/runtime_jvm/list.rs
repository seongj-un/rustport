//! `java.util.List`.

use std::cell::RefCell;
use std::rc::Rc;

use super::Iterate;
use super::array_list::Growing;
use super::collection::{CollectionOps, ListKind, collection_handle};
use super::exceptions::{
    illegal_argument, index_out_of_bounds, no_such_element, unsupported_operation,
};
use super::list_iterator::{Manner, Walk};
use super::reversed_list::Reversed;
use super::sub_list::Sub;
use super::{Collection, Comparator, Object, OrThrow, Throwable, ToCollection, sorting};

/// A `List<T>`, whatever made it: `ArrayList::new()`, `LinkedList::new()`,
/// [`List::of`], `subList`, `Arrays.asList` or an unmodifiable view. Copies
/// are the same list. Changing one that cannot be changed throws
/// `UnsupportedOperationException`.
///
/// An index outside the list is `IndexOutOfBoundsException`.
pub struct List<T: Object>(pub(super) Rc<dyn ListOps<T>>);

collection_handle!(List);

pub(super) type Change<'a, T> = dyn FnMut(T) -> Result<T, Throwable> + 'a;

/// What a kind of list does in its own way. The rest is as in
/// `AbstractList`, which cannot be changed, and `List`.
pub(super) trait ListOps<T: Object>: CollectionOps<T> {
    /// This same list.
    fn list(self: Rc<Self>) -> List<T>;

    fn get(&self, index: i32) -> Result<T, Throwable>;

    fn set(&self, _index: i32, _x: T) -> Result<T, Throwable> {
        unsupported_operation()
    }

    fn insert(&self, _index: i32, _x: T) -> Result<(), Throwable> {
        unsupported_operation()
    }

    fn insert_all(&self, index: i32, other: &Collection<T>) -> Result<bool, Throwable> {
        check_position(index, self.size())?;
        let mut changed = false;
        for (at, x) in (index..).zip(other) {
            self.insert(at, x)?;
            changed = true;
        }
        Ok(changed)
    }

    fn take(&self, _index: i32) -> Result<T, Throwable> {
        unsupported_operation()
    }

    /// Takes out the elements `from..to`.
    fn remove_range(&self, from: i32, to: i32) {
        for _ in from..to {
            self.take(from).or_throw();
        }
    }

    fn index_of(self: Rc<Self>, x: &T) -> i32 {
        self.walk(false).find(x)
    }

    fn last_index_of(self: Rc<Self>, x: &T) -> i32 {
        self.walk(true).find(x)
    }

    fn sort(self: Rc<Self>, by: Option<&Comparator<T>>) {
        sort_copy(&self.list(), by);
    }

    fn replace_all(self: Rc<Self>, change: &mut Change<'_, T>) -> Result<(), Throwable> {
        self.walk(false).replace_all(change)
    }

    fn sub_list(self: Rc<Self>, from: i32, to: i32) -> Result<List<T>, Throwable> {
        Sub::of(self.list(), from, to)
    }

    fn reversed(self: Rc<Self>) -> List<T> {
        Reversed::of(self.list())
    }

    /// `listIterator()`, or from the end on `back`wards.
    fn walk(self: Rc<Self>, back: bool) -> Walk<T> {
        Walk::new(self.list(), back)
    }

    /// `removeFirst()` or `removeLast()`.
    fn take_end(&self, last: bool) -> Result<T, Throwable> {
        let size = self.size();
        if size == 0 {
            return Err(no_such_element());
        }
        self.take(if last { size - 1 } else { 0 })
    }

    /// The size, also of a sublist that must not be used any more.
    fn length(&self) -> i32 {
        self.size()
    }

    /// Counts the changes, for an iterator or a sublist to see that the
    /// list was changed by other means.
    fn changes(&self) -> u32 {
        0
    }

    /// How `equals` and `hashCode` go through this list.
    fn kind(&self) -> ListKind {
        ListKind::Plain
    }

    /// How an iterator of this list does its checks.
    fn manner(&self) -> Manner {
        Manner::Array
    }

    /// Whether `Collections.unmodifiableList` made it.
    fn is_read_only(&self) -> bool {
        false
    }

    /// Whether it refuses every change before it looks at anything, as what
    /// `List.of` makes does.
    fn refuses_changes(&self) -> bool {
        false
    }

    /// The `ArrayList` this is.
    fn array_list(self: Rc<Self>) -> Option<Rc<Growing<T>>> {
        None
    }
}

/// `IndexOutOfBoundsException` for a place to add at.
pub(super) fn check_position(index: i32, size: i32) -> Result<(), Throwable> {
    if index < 0 || index > size {
        return Err(outside(index, size));
    }
    Ok(())
}

pub(super) fn outside(index: i32, size: i32) -> Throwable {
    index_out_of_bounds(&format!("Index: {index}, Size: {size}"))
}

/// Sorts a copy and then puts the elements in their places, so nothing has
/// changed when a comparison throws.
pub(super) fn sort_copy<T: Object>(list: &List<T>, by: Option<&Comparator<T>>) {
    let sorted = RefCell::new(list.0.clone().to_vec());
    let size = sorted.borrow().len();
    sorting::sort(&sorted, 0, size, by, &|| ());
    let it = list.0.clone().walk(false);
    for x in sorted.take() {
        it.next().or_throw();
        it.set(x).or_throw();
    }
}

/// `IndexOutOfBoundsException` for an element.
pub(super) fn check_index(index: i32, size: i32) -> Result<(), Throwable> {
    if index < 0 || index >= size {
        return Err(no_element(index, size));
    }
    Ok(())
}

pub(super) fn no_element(index: i32, size: i32) -> Throwable {
    index_out_of_bounds(&format!("Index {index} out of bounds for length {size}"))
}

/// The exceptions of `subList(from, to)`.
pub(super) fn check_range(from: i32, to: i32, size: i32) -> Result<(), Throwable> {
    if from < 0 {
        return Err(index_out_of_bounds(&format!("fromIndex = {from}")));
    }
    if to > size {
        return Err(index_out_of_bounds(&format!("toIndex = {to}")));
    }
    if from > to {
        let message = format!("fromIndex({from}) > toIndex({to})");
        return Err(illegal_argument(&message));
    }
    Ok(())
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
        self.0.clone().reversed()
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
        self.0.take_end(false)
    }

    /// `list.removeLast()`.
    pub fn remove_last(&self) -> Result<T, Throwable> {
        self.0.take_end(true)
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
            return Err(no_such_element());
        }
        Ok(())
    }
}
