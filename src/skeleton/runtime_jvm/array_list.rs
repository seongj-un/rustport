//! `java.util.ArrayList`, and the storage of `Vector`, `Stack` and
//! `LinkedList` with it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use super::array::{bad_copy, bad_index};
use super::collection::{Action, CollectionOps, Sort, Test, each, remove_where};
use super::deque::DequeOps;
use super::exceptions::{concurrent_modification, illegal_argument, no_such_element};
use super::list::{Change, ListOps, check_index, check_position, outside, sort_copy};
use super::list_iterator::{Manner, Walk};
use super::queue::QueueOps;
use super::{Collection, Comparator, Iterator, List, Object, OrThrow, Throwable, ToCollection};
use super::{sorting, throw, unsupported};

/// Makes a `List<T>` that is a `java.util.ArrayList`: `ArrayList::new()`.
pub struct ArrayList;

#[allow(clippy::new_ret_no_self)]
impl ArrayList {
    /// `new ArrayList<>()`.
    pub fn new<T: Object>() -> List<T> {
        List(Rc::new(Growing::new(Kind::Array, Vec::new())))
    }

    /// `new ArrayList<>(capacity)`: `IllegalArgumentException` for a
    /// negative one.
    pub fn with_capacity<T: Object>(capacity: i32) -> Result<List<T>, Throwable> {
        let Ok(size) = usize::try_from(capacity) else {
            return Err(illegal_argument(&format!("Illegal Capacity: {capacity}")));
        };
        let list = Growing::new(Kind::Array, Vec::new());
        list.capacity.set(Some(size));
        Ok(List(Rc::new(list)))
    }

    /// `new ArrayList<>(c)`.
    pub fn from<T: Object>(c: &impl ToCollection<T>) -> List<T> {
        let elements = c.to_collection().0.to_vec();
        let list = Growing::new(Kind::Array, Vec::new());
        list.capacity.set(Some(elements.len()));
        list.elements.replace(elements.into());
        List(Rc::new(list))
    }
}

/// Which class a [`Growing`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Array,
    Linked,
    /// A `Stack`, which is a `Vector`.
    Vector,
}

/// A list that grows and shrinks.
pub(super) struct Growing<T> {
    kind: Kind,
    elements: RefCell<VecDeque<T>>,
    changes: Cell<u32>,
    /// How many elements the JDK's array has place for; none before an
    /// `ArrayList` made without a capacity gets its first element.
    capacity: Cell<Option<usize>>,
    /// Counts the arrays the JDK would have had.
    arrays: Cell<u32>,
    /// How many methods are at work that go on with the array they started
    /// with, whatever the closure they call does to the list, and what those
    /// arrays held when a longer one took their place.
    at_work: Cell<u32>,
    past: RefCell<Vec<(u32, Vec<T>)>>,
}

/// A method at work with an array.
struct Work<'a, T: Object> {
    list: &'a Growing<T>,
    array: u32,
}

impl<T: Object> Work<'_, T> {
    /// The element at `i` in the array: `null` past its end.
    fn at(&self, i: usize) -> T {
        let x = if self.array == self.list.arrays.get() {
            self.list.elements.borrow().get(i).cloned()
        } else {
            let past = self.list.past.borrow();
            let mut arrays = past.iter().filter(|(array, _)| *array == self.array);
            arrays.next().and_then(|(_, array)| array.get(i).cloned())
        };
        x.or_else(T::null)
            .unwrap_or_else(|| unsupported("the null in a place of a list that has no element"))
    }
}

impl<T: Object> Drop for Work<'_, T> {
    fn drop(&mut self) {
        let at_work = self.list.at_work.get() - 1;
        self.list.at_work.set(at_work);
        if at_work == 0 {
            self.list.past.take();
        }
    }
}

impl<T: Object> Growing<T> {
    pub(super) fn new(kind: Kind, elements: Vec<T>) -> Growing<T> {
        Growing {
            kind,
            elements: RefCell::new(elements.into()),
            changes: Cell::new(0),
            capacity: Cell::new((kind == Kind::Vector).then_some(10)),
            arrays: Cell::new(0),
            at_work: Cell::new(0),
            past: RefCell::default(),
        }
    }

    fn len(&self) -> usize {
        self.elements.borrow().len()
    }

    fn work(&self) -> Work<'_, T> {
        self.at_work.set(self.at_work.get() + 1);
        Work {
            list: self,
            array: self.arrays.get(),
        }
    }

    fn changed(&self) {
        self.changes.set(self.changes.get().wrapping_add(1));
    }

    /// Makes place for `more` elements, as the JDK does.
    fn reserve(&self, more: usize) {
        let least = self.len() + more;
        let capacity = self.capacity.get().unwrap_or(0);
        if self.kind == Kind::Linked || least <= capacity {
            return;
        }
        let grown = match (self.kind, self.capacity.get()) {
            (Kind::Vector, _) => capacity * 2,
            (_, None) => 10,
            _ => capacity + capacity / 2,
        };
        self.capacity.set(Some(grown.max(least)));
        if self.at_work.get() > 0 {
            let elements = self.elements.borrow().iter().cloned().collect();
            let past = (self.arrays.get(), elements);
            self.past.borrow_mut().push(past);
        }
        self.arrays.set(self.arrays.get().wrapping_add(1));
    }

    /// The exception for an index that is not that of an element.
    fn check(&self, index: i32) -> Result<usize, Throwable> {
        let size = self.size();
        if (0..size).contains(&index) {
            return Ok(index as usize);
        }
        match self.kind {
            Kind::Array => check_index(index, size)?,
            Kind::Linked => return Err(outside(index, size)),
            Kind::Vector if index < 0 => {
                return Err(bad_index(index, self.capacity.get().unwrap_or(0)));
            }
            Kind::Vector => return Err(out_of_range(&index.to_string())),
        }
        Ok(index as usize)
    }

    /// The element at `i` of the array, which may be past the last one.
    pub(super) fn place(&self, i: usize) -> Result<T, Throwable> {
        let places = self.capacity.get().unwrap_or(0);
        match self.elements.borrow().get(i).cloned() {
            None if i >= places => Err(bad_index(i as i32, places)),
            x => Ok(x.or_else(T::null).unwrap_or_else(|| {
                unsupported("the null in a place of a list that has no element")
            })),
        }
    }

    /// `removeIf` for the elements `from..to`: all are tested before the
    /// first is removed.
    pub(super) fn remove_where(
        &self,
        from: usize,
        to: usize,
        test: &mut Test<'_, T>,
    ) -> Result<bool, Throwable> {
        let (changes, work) = (self.changes.get(), self.work());
        let mut doomed = vec![false; to - from];
        for i in from..to {
            doomed[i - from] = test(work.at(i))?;
        }
        if self.changes.get() != changes {
            return Err(concurrent_modification());
        }
        if !doomed.contains(&true) {
            return Ok(false);
        }
        let mut at = 0;
        self.elements.borrow_mut().retain(|_| {
            at += 1;
            !(from + 1..=to).contains(&at) || !doomed[at - 1 - from]
        });
        self.changed();
        Ok(true)
    }

    /// `removeAll`, or `retainAll` with `keep`, for the elements `from..to`:
    /// each is moved to its new place before the next one is looked for.
    pub(super) fn remove_found(
        &self,
        from: usize,
        to: usize,
        other: &Collection<T>,
        keep: bool,
    ) -> bool {
        let gap = Gap {
            list: self,
            kept: Cell::new(from),
            next: Cell::new(from),
            to,
        };
        while gap.next.get() < to {
            let x = self.elements.borrow()[gap.next.get()].clone();
            if other.contains(&x) == keep {
                self.elements.borrow_mut()[gap.kept.get()] = x;
                gap.kept.set(gap.kept.get() + 1);
            }
            gap.next.set(gap.next.get() + 1);
        }
        gap.kept.get() < to
    }

    /// `sort` for the elements `from..to`, in their places.
    pub(super) fn sort_where(&self, from: usize, to: usize, by: Option<&Comparator<T>>) {
        let changes = self.changes.get();
        sorting::sort(&self.elements, from, to, by, &|| {
            if self.changes.get() != changes {
                unsupported("a comparator that changes the size of the list it sorts");
            }
        });
    }

    /// `replaceAll` for the elements `from..to`.
    pub(super) fn replace_where(
        &self,
        from: usize,
        to: usize,
        change: &mut Change<'_, T>,
    ) -> Result<(), Throwable> {
        let (changes, work) = (self.changes.get(), self.work());
        let places = self.capacity.get().unwrap_or(0);
        for i in from..to {
            if i >= places {
                return Err(bad_index(i as i32, places));
            }
            let x = change(work.at(i))?;
            if self.arrays.get() == work.array {
                match self.elements.borrow_mut().get_mut(i) {
                    Some(place) => *place = x,
                    None if self.changes.get() != changes || x.is_null() => {}
                    None => unsupported("a change of a place that has no element"),
                }
            }
            if self.changes.get() != changes {
                return Err(concurrent_modification());
            }
        }
        Ok(())
    }
}

/// Closes the gap that `removeAll` leaves, also when a comparison throws.
struct Gap<'a, T: Object> {
    list: &'a Growing<T>,
    kept: Cell<usize>,
    next: Cell<usize>,
    to: usize,
}

impl<T: Object> Drop for Gap<'_, T> {
    fn drop(&mut self) {
        let (kept, next) = (self.kept.get(), self.next.get().min(self.to));
        if kept < next {
            self.list.elements.borrow_mut().drain(kept..next);
            let changes = self.list.changes.get();
            self.list
                .changes
                .set(changes.wrapping_add((next - kept) as u32));
        }
    }
}

/// The exception of a `Vector`.
fn out_of_range(what: &str) -> Throwable {
    Throwable::new(
        "java.lang.ArrayIndexOutOfBoundsException",
        ["Array index out of range: ", what].concat(),
    )
}

impl<T: Object> CollectionOps<T> for Growing<T> {
    fn class_name(&self) -> &'static str {
        match self.kind {
            Kind::Array => "java.util.ArrayList",
            Kind::Linked => "java.util.LinkedList",
            Kind::Vector => "java.util.Stack",
        }
    }

    fn sort_of(&self) -> Sort {
        Sort::List
    }

    fn size(&self) -> i32 {
        self.len() as i32
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        Iterator::new(Walk::new(self.list(), false))
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        self.elements.borrow().iter().cloned().collect()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.index_of(x) >= 0
    }

    fn add(self: Rc<Self>, x: T) -> bool {
        self.reserve(1);
        self.changed();
        self.elements.borrow_mut().push_back(x);
        true
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.insert_all(self.size(), other).or_throw()
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        if self.kind == Kind::Vector {
            self.changed();
        }
        let at = self.clone().index_of(x);
        at >= 0 && self.take(at).is_ok()
    }

    fn remove_if(self: Rc<Self>, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        match self.kind {
            Kind::Linked => remove_where(&self.iterator(), test),
            _ => self.remove_where(0, self.len(), test),
        }
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        match self.kind {
            Kind::Array => self.remove_found(0, self.len(), other, false),
            _ => self.remove_if(&mut |x| Ok(other.contains(&x))).or_throw(),
        }
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        match self.kind {
            Kind::Array => self.remove_found(0, self.len(), other, true),
            _ => self.remove_if(&mut |x| Ok(!other.contains(&x))).or_throw(),
        }
    }

    fn clear(self: Rc<Self>) {
        self.changed();
        self.elements.borrow_mut().clear();
    }

    fn for_each(self: Rc<Self>, action: &mut Action<'_, T>) -> Result<(), Throwable> {
        if self.kind == Kind::Linked {
            return each(&self.iterator(), action);
        }
        let changes = self.changes.get();
        for i in 0..self.len() {
            let x = self.elements.borrow()[i].clone();
            action(x)?;
            if self.changes.get() != changes {
                return Err(concurrent_modification());
            }
        }
        Ok(())
    }
}

impl<T: Object> ListOps<T> for Growing<T> {
    fn list(self: Rc<Self>) -> List<T> {
        List(self)
    }

    fn get(&self, index: i32) -> Result<T, Throwable> {
        let at = self.check(index)?;
        Ok(self.elements.borrow()[at].clone())
    }

    fn set(&self, index: i32, x: T) -> Result<T, Throwable> {
        let at = self.check(index)?;
        Ok(std::mem::replace(&mut self.elements.borrow_mut()[at], x))
    }

    fn insert(&self, index: i32, x: T) -> Result<(), Throwable> {
        let size = self.size();
        if self.kind == Kind::Vector {
            if index > size {
                return Err(Throwable::new(
                    "java.lang.ArrayIndexOutOfBoundsException",
                    format!("{index} > {size}"),
                ));
            }
            self.changed();
            self.reserve(1);
            if index < 0 {
                let places = self.capacity.get().unwrap_or(0);
                return Err(bad_copy(&format!(
                    "source index {index} out of bounds for object array[{places}]"
                )));
            }
        } else {
            check_position(index, size)?;
            self.changed();
            self.reserve(1);
        }
        self.elements.borrow_mut().insert(index as usize, x);
        Ok(())
    }

    fn insert_all(&self, index: i32, other: &Collection<T>) -> Result<bool, Throwable> {
        let size = self.size();
        if self.kind == Kind::Vector && !(0..=size).contains(&index) {
            return Err(out_of_range(&index.to_string()));
        }
        check_position(index, size)?;
        let added = other.0.clone().to_vec();
        let at = index as usize;
        if self.kind != Kind::Linked || !added.is_empty() {
            self.changed();
        }
        if added.is_empty() {
            return Ok(false);
        }
        self.reserve(added.len());
        let mut elements = self.elements.borrow_mut();
        let tail = elements.split_off(at);
        elements.extend(added);
        elements.extend(tail);
        Ok(true)
    }

    fn take(&self, index: i32) -> Result<T, Throwable> {
        let at = self.check(index);
        if self.kind == Kind::Vector || at.is_ok() {
            self.changed();
        }
        let at = at?;
        let taken = self.elements.borrow_mut().remove(at);
        taken.ok_or_else(concurrent_modification)
    }

    fn remove_range(&self, from: i32, to: i32) {
        let size = self.size();
        if self.kind == Kind::Linked {
            check_position(from, size).or_throw();
        }
        let end = to.min(size);
        if self.kind != Kind::Linked || from < end {
            self.changed();
        }
        if to > size && self.kind != Kind::Linked {
            let left = size - to;
            throw(bad_copy(&format!("length {left} is negative")));
        }
        self.elements
            .borrow_mut()
            .drain(from as usize..end as usize);
        if to > size {
            throw(no_such_element());
        }
    }

    fn index_of(self: Rc<Self>, x: &T) -> i32 {
        find(0..self.len(), &self.elements, x)
    }

    fn last_index_of(self: Rc<Self>, x: &T) -> i32 {
        find((0..self.len()).rev(), &self.elements, x)
    }

    fn sort(self: Rc<Self>, by: Option<&Comparator<T>>) {
        if self.kind == Kind::Linked {
            return sort_copy(&self.list(), by);
        }
        self.sort_where(0, self.len(), by);
        self.changed();
    }

    fn replace_all(self: Rc<Self>, change: &mut Change<'_, T>) -> Result<(), Throwable> {
        if self.kind == Kind::Linked {
            return Walk::new(self.list(), false).replace_all(change);
        }
        self.replace_where(0, self.len(), change)?;
        self.changed();
        Ok(())
    }

    fn changes(&self) -> u32 {
        self.changes.get()
    }

    fn manner(&self) -> Manner {
        match self.kind {
            Kind::Linked => Manner::Linked,
            _ => Manner::Array,
        }
    }

    fn array_list(self: Rc<Self>) -> Option<Rc<Growing<T>>> {
        (self.kind == Kind::Array).then_some(self)
    }
}

/// The first of the places `among` whose element equals `x`, or -1.
fn find<T: Object>(
    mut among: impl std::iter::Iterator<Item = usize>,
    elements: &RefCell<VecDeque<T>>,
    x: &T,
) -> i32 {
    let found = if T::PLAIN {
        let elements = elements.borrow();
        among.find(|i| x.equals(&elements[*i]))
    } else {
        among.find(|i| {
            let y = elements.borrow().get(*i).cloned();
            y.is_some_and(|y| x.equals(&y))
        })
    };
    found.map_or(-1, |i| i as i32)
}

impl<T: Object> QueueOps<T> for Growing<T> {
    fn poll(&self) -> Option<T> {
        self.peek()?;
        self.changed();
        self.elements.borrow_mut().pop_front()
    }

    fn peek(&self) -> Option<T> {
        self.elements.borrow().front().cloned()
    }
}

impl<T: Object> DequeOps<T> for Growing<T> {
    fn add_first(&self, x: T) {
        self.changed();
        self.elements.borrow_mut().push_front(x);
    }

    fn poll_last(&self) -> Option<T> {
        self.peek_last()?;
        self.changed();
        self.elements.borrow_mut().pop_back()
    }

    fn peek_last(&self) -> Option<T> {
        self.elements.borrow().back().cloned()
    }

    fn descending_iterator(self: Rc<Self>) -> Iterator<T> {
        Iterator::new(Walk::new(self.list(), true))
    }
}
