//! `java.util.ArrayList`, and the storage of `Vector`, `Stack` and
//! `LinkedList` with it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use super::array::{bad_copy, bad_index};
use super::collection::{Action, CollectionOps, ListKind, Sort, Test, each, remove_where};
use super::deque::DequeOps;
use super::exceptions::{concurrent_modification, illegal_argument, no_such_element};
use super::list::{Change, ListOps, check_index, check_position, outside, sort_copy};
use super::list_iterator::{Manner, Walk};
use super::past_arrays::{PastArrays, Work};
use super::pipeline::{Facts, Source, Step};
use super::queue::QueueOps;
use super::stream_sources::Start;
use super::{Collection, Comparator, Iterator, List, Object, OrThrow, Throwable, ToCollection};
use super::{attempt, sorting, throw, unsupported};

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
            return Err(illegal_argument(format!("Illegal Capacity: {capacity}")));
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
    arrays: PastArrays<Vec<T>>,
}

impl<T: Object> Growing<T> {
    pub(super) fn new(kind: Kind, elements: Vec<T>) -> Growing<T> {
        Growing {
            kind,
            elements: RefCell::new(elements.into()),
            changes: Cell::new(0),
            capacity: Cell::new((kind == Kind::Vector).then_some(10)),
            arrays: PastArrays::default(),
        }
    }

    fn len(&self) -> usize {
        self.elements.borrow().len()
    }

    /// The element at `i` of the array that a method works with: `null`
    /// past its end.
    fn seen(&self, work: &Work<'_, Vec<T>>, i: usize) -> T {
        let x = match work.is_current() {
            true => self.elements.borrow().get(i).cloned(),
            false => work.past(|array| array.get(i).cloned()).flatten(),
        };
        x.or_else(T::null)
            .unwrap_or_else(|| unsupported("the null in a place that has no element"))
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
        let elements = || self.elements.borrow().iter().cloned().collect();
        self.arrays.replaced(elements);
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
            x => Ok(x
                .or_else(T::null)
                .unwrap_or_else(|| unsupported("the null in a place that has no element"))),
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
        let (changes, work) = (self.changes.get(), self.arrays.work());
        let mut doomed = vec![false; to - from];
        for i in from..to {
            doomed[i - from] = test(self.seen(&work, i))?;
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
        let changes = self.changes.get();
        let (mut kept, mut next) = (from, from);
        // An exception leaves the elements after it as they are, and the
        // gap is closed all the same.
        let done = attempt(|| {
            while next < to && self.changes.get() == changes {
                let x = self.elements.borrow()[next].clone();
                if other.contains(&x) == keep && self.changes.get() == changes {
                    self.elements.borrow_mut()[kept] = x;
                    kept += 1;
                }
                next += 1;
            }
            Ok(())
        });
        if self.changes.get() != changes {
            unsupported("an equals that changes the list which asks it");
        }
        if kept < next {
            self.elements.borrow_mut().drain(kept..next);
            let gone = (next - kept) as u32;
            self.changes.set(changes.wrapping_add(gone));
        }
        done.or_throw();
        kept < next
    }

    /// The source of a stream over the places `look` gives when the stream
    /// runs: from, to, and the changes the list had by then.
    pub(super) fn source_of(
        list: Rc<Growing<T>>,
        look: impl Fn() -> (usize, usize, u32) + 'static,
    ) -> Start<T> {
        let source = Places {
            list,
            look: Box::new(look),
            left: None,
        };
        (Box::new(source), Facts::default())
    }

    /// The first of the places `among` whose element equals `x`, or -1.
    fn find(&self, mut among: impl std::iter::Iterator<Item = usize>, x: &T) -> i32 {
        let found = if T::PLAIN {
            let elements = self.elements.borrow();
            among.find(|i| x.equals(&elements[*i]))
        } else {
            let changes = self.changes.get();
            among.find(|i| {
                let y = self.elements.borrow().get(*i).cloned();
                let found = y.is_some_and(|y| x.equals(&y));
                // The JDK goes on from the element, wherever it is now.
                if !found && self.kind == Kind::Linked && self.changes.get() != changes {
                    unsupported("an equals that changes the list which asks it");
                }
                found
            })
        };
        found.map_or(-1, |i| i as i32)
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
        let (changes, work) = (self.changes.get(), self.arrays.work());
        let places = self.capacity.get().unwrap_or(0);
        for i in from..to {
            if i >= places {
                return Err(bad_index(i as i32, places));
            }
            let x = change(self.seen(&work, i))?;
            if work.is_current() {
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

/// A stream over a part of the array.
struct Places<T: Object> {
    list: Rc<Growing<T>>,
    look: Box<dyn Fn() -> (usize, usize, u32)>,
    left: Option<(usize, usize, u32)>,
}

impl<T: Object> Places<T> {
    fn left(&mut self) -> (usize, usize, u32) {
        *self.left.get_or_insert_with(&self.look)
    }

    fn is_changed(&self, changes: u32) -> bool {
        self.list.changes.get() != changes
    }

    /// The JDK goes on from an element, wherever it is now.
    fn stop_when_linked(&self, changes: u32) {
        if self.list.kind == Kind::Linked && self.is_changed(changes) {
            unsupported("a LinkedList that is changed while a stream goes through it");
        }
    }
}

impl<T: Object> Source<T> for Places<T> {
    fn size(&mut self) -> Option<i64> {
        let (at, end, _) = self.left();
        Some((end - at) as i64)
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        let (at, end, changes) = self.left();
        self.left = Some((end, end, changes));
        self.stop_when_linked(changes);
        let work = self.list.arrays.work();
        for i in at..end {
            to(self.list.seen(&work, i))?;
            self.stop_when_linked(changes);
        }
        match self.is_changed(changes) {
            true => Err(concurrent_modification()),
            false => Ok(()),
        }
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        let (at, end, changes) = self.left();
        if at >= end {
            return Ok(false);
        }
        self.stop_when_linked(changes);
        self.left = Some((at + 1, end, changes));
        to(self.list.place(at)?)?;
        match self.is_changed(changes) {
            true => Err(concurrent_modification()),
            false => Ok(true),
        }
    }
}

/// The exception of a `Vector`, and of `Arrays.sort` behind the end.
pub(super) fn out_of_range(what: &str) -> Throwable {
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

    fn as_list(self: Rc<Self>) -> Option<List<T>> {
        Some(self.list())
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
        let changes = self.changes.get();
        let at = self.clone().index_of(x);
        if at < 0 {
            return false;
        }
        let changed = self.changes.get() != changes;
        if at >= self.size() || changed && self.kind != Kind::Vector {
            unsupported("an equals that changes the list which asks it");
        }
        self.take(at).is_ok()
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

    fn source(self: Rc<Self>) -> Start<T> {
        let list = self.clone();
        let look = move || (0, list.len(), list.changes.get());
        Growing::source_of(self, look)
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
        if at > self.len() {
            unsupported("a collection that changes the list it is added to");
        }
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
        self.find(0..self.len(), x)
    }

    fn last_index_of(self: Rc<Self>, x: &T) -> i32 {
        self.find((0..self.len()).rev(), x)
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

    fn kind(&self) -> ListKind {
        match self.kind {
            Kind::Array => ListKind::Array,
            _ => ListKind::Plain,
        }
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
