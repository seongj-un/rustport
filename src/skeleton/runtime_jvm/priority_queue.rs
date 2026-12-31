//! `java.util.PriorityQueue`.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use super::collection::{Action, CollectionOps, Test};
use super::comparator::natural;
use super::exceptions::{concurrent_modification, illegal_state, no_such_element, null_pointer};
use super::past_arrays::{PastArrays, Work};
use super::pipeline::{Facts, Source, Step};
use super::queue::QueueOps;
use super::stream_sources::Start;
use super::{
    Collection, Comparator, Iterate, Iterator, Object, OrThrow, Queue, Throwable, ToCollection,
    throw, unsupported,
};

/// Makes a `Queue<T>` whose head is the least element:
/// `PriorityQueue::new()`. A walk over it and its text show the JDK's heap.
pub struct PriorityQueue;

#[allow(clippy::new_ret_no_self)]
impl PriorityQueue {
    /// `new PriorityQueue<>()`: in natural order.
    pub fn new<T: Object>() -> Queue<T> {
        Queue(Rc::new(Heap::new(11, None)))
    }

    /// `new PriorityQueue<>(capacity)`: `IllegalArgumentException` below 1.
    pub fn with_capacity<T: Object>(capacity: i32) -> Result<Queue<T>, Throwable> {
        Ok(Queue(Rc::new(Heap::new(places(capacity)?, None))))
    }

    /// `new PriorityQueue<>(by)`.
    pub fn with_comparator<T: Object>(by: &Comparator<T>) -> Queue<T> {
        Queue(Rc::new(Heap::new(11, Some(by.clone()))))
    }

    /// `new PriorityQueue<>(capacity, by)`.
    pub fn with_capacity_and_comparator<T: Object>(
        capacity: i32,
        by: &Comparator<T>,
    ) -> Result<Queue<T>, Throwable> {
        let heap = Heap::new(places(capacity)?, Some(by.clone()));
        Ok(Queue(Rc::new(heap)))
    }

    /// `new PriorityQueue<>(c)`: with the order of `c` when it is a sorted
    /// set or a priority queue, else natural.
    pub fn from<T: Object>(c: &impl ToCollection<T>) -> Queue<T> {
        let c = c.to_collection();
        let order = c.0.clone().order();
        let elements = c.0.to_vec();
        let ordered = order.is_some();
        let by = order.flatten();
        if (elements.len() == 1 || by.is_some()) && elements.iter().any(Object::is_null) {
            null_pointer();
        }
        let heap = Heap::new(elements.len().max(1), by);
        heap.size.set(elements.len());
        for (i, x) in elements.into_iter().enumerate() {
            heap.put(i, Some(x));
        }
        if !ordered {
            heap.order_all();
        }
        Queue(Rc::new(heap))
    }
}

fn places(capacity: i32) -> Result<usize, Throwable> {
    match capacity < 1 {
        true => Err(Throwable::without_message(
            "java.lang.IllegalArgumentException",
        )),
        false => Ok(capacity as usize),
    }
}

/// A heap in an array: the two after the element at `i` are at `2 * i + 1`
/// and `2 * i + 2`, and none is less than it. It moves elements step by step
/// as the JDK does, so it is as there when a comparison throws.
struct Heap<T: Object> {
    /// The places used so far, of an array with `capacity`.
    places: RefCell<Vec<Option<T>>>,
    capacity: Cell<usize>,
    size: Cell<usize>,
    by: Option<Comparator<T>>,
    changes: Cell<u32>,
    arrays: PastArrays<Vec<Option<T>>>,
}

impl<T: Object> Heap<T> {
    fn new(capacity: usize, by: Option<Comparator<T>>) -> Heap<T> {
        Heap {
            places: RefCell::default(),
            capacity: Cell::new(capacity),
            size: Cell::new(0),
            by,
            changes: Cell::new(0),
            arrays: PastArrays::default(),
        }
    }

    fn at(&self, i: usize) -> Option<T> {
        self.places.borrow().get(i).cloned().flatten()
    }

    fn put(&self, i: usize, x: Option<T>) {
        let mut places = self.places.borrow_mut();
        if i == places.len() {
            places.push(x);
        } else {
            places[i] = x;
        }
    }

    fn changed(&self) {
        self.changes.set(self.changes.get().wrapping_add(1));
    }

    /// The order of two elements; the JDK calls the first `receiver`.
    fn compare(&self, a: &T, b: &T, receiver: &str) -> i32 {
        let changes = self.changes.get();
        let order = match &self.by {
            Some(by) => by.compare(a, b),
            None => natural(a, b, receiver),
        };
        if self.changes.get() != changes {
            unsupported("a comparison that changes the queue it orders");
        }
        order
    }

    /// Puts `x` at `i` or, while it is less than the one before it, there.
    fn rise(&self, mut i: usize, x: T) -> usize {
        while i > 0 {
            let up = (i - 1) / 2;
            let Some(other) = self.at(up) else { break };
            if self.compare(&x, &other, "\"key\"") >= 0 {
                break;
            }
            self.put(i, Some(other));
            i = up;
        }
        self.put(i, Some(x));
        i
    }

    /// Puts `x` at `i` or, while it is greater than one of the two after it,
    /// where the lesser one is.
    fn sink(&self, mut i: usize, x: T) -> usize {
        let size = self.size.get();
        while i < size / 2 {
            let mut down = 2 * i + 1;
            let Some(mut least) = self.at(down) else {
                break;
            };
            if let Some(other) = self.at(down + 1).filter(|_| down + 1 < size) {
                if self.compare(&least, &other, "\"c\"") > 0 {
                    down += 1;
                    least = other;
                }
            }
            if self.compare(&x, &least, "\"key\"") <= 0 {
                break;
            }
            self.put(i, Some(least));
            i = down;
        }
        self.put(i, Some(x));
        i
    }

    /// Makes a heap of the elements as they are.
    fn order_all(&self) {
        for i in (0..self.size.get() / 2).rev() {
            if let Some(x) = self.at(i) {
                self.sink(i, x);
            }
        }
    }

    fn offer(&self, x: T) {
        if x.is_null() {
            null_pointer();
        }
        self.changed();
        let size = self.size.get();
        let capacity = self.capacity.get();
        if size >= capacity {
            let more = if capacity < 64 {
                capacity + 2
            } else {
                capacity / 2
            };
            self.arrays.replaced(|| self.places.borrow().clone());
            self.capacity.set(capacity + more);
        }
        self.rise(size, x);
        self.size.set(size + 1);
    }

    /// Takes the element at `i` out. The last one takes its place; it is
    /// given back when it is before `i` then.
    fn remove_at(&self, i: usize) -> Option<T> {
        if i >= self.size.get() {
            unsupported("an equals that changes the queue which asks it");
        }
        self.changed();
        let last = self.size.get() - 1;
        self.size.set(last);
        let moved = self.places.borrow_mut()[last].take();
        let moved = moved.filter(|_| last != i)?;
        if self.sink(i, moved.clone()) != i || self.rise(i, moved.clone()) == i {
            return None;
        }
        Some(moved)
    }

    fn find(&self, is: impl Fn(&T) -> bool) -> Option<usize> {
        (0..self.size.get()).find(|i| self.at(*i).is_some_and(|x| is(&x)))
    }

    /// What is at `i` of the array that a method works with.
    fn place(&self, work: &Work<'_, Vec<Option<T>>>, i: usize) -> Option<T> {
        match work.is_current() {
            true => self.at(i),
            false => work
                .past(|places| places.get(i).cloned().flatten())
                .flatten(),
        }
    }

    fn seen(&self, work: &Work<'_, Vec<Option<T>>>, i: usize) -> T {
        self.place(work, i)
            .or_else(T::null)
            .unwrap_or_else(|| unsupported("the null in a place that has no element"))
    }

    /// `removeIf`: the elements are tested first, and the ones that stay
    /// are made a heap again.
    fn remove_where(&self, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        self.changed();
        let (changes, work) = (self.changes.get(), self.arrays.work());
        let mut doomed = vec![false; self.size.get()];
        for (i, doomed) in doomed.iter_mut().enumerate() {
            *doomed = test(self.seen(&work, i))?;
        }
        if self.changes.get() != changes {
            return Err(concurrent_modification());
        }
        if !doomed.contains(&true) {
            return Ok(false);
        }
        let mut size = 0;
        for i in (0..doomed.len()).filter(|i| !doomed[*i]) {
            self.put(size, self.at(i));
            size += 1;
        }
        self.places.borrow_mut()[size..].fill(None);
        self.size.set(size);
        self.order_all();
        Ok(true)
    }
}

impl<T: Object> CollectionOps<T> for Heap<T> {
    fn class_name(&self) -> &'static str {
        "java.util.PriorityQueue"
    }

    fn order(self: Rc<Self>) -> Option<Option<Comparator<T>>> {
        Some(self.by.clone())
    }

    fn size(&self) -> i32 {
        self.size.get() as i32
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        Iterator::new(Places {
            at: Cell::new(0),
            last: Cell::new(None),
            missed: RefCell::default(),
            missed_last: RefCell::new(None),
            changes: Cell::new(self.changes.get()),
            heap: self,
        })
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        let places = self.places.borrow();
        places[..self.size.get()]
            .iter()
            .flatten()
            .cloned()
            .collect()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.find(|y| x.equals(y)).is_some()
    }

    fn add(self: Rc<Self>, x: T) -> bool {
        self.offer(x);
        true
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        if std::ptr::addr_eq(Rc::as_ptr(&self), Rc::as_ptr(&other.0)) {
            throw(Throwable::without_message(
                "java.lang.IllegalArgumentException",
            ));
        }
        let mut is_any = false;
        for x in other {
            self.offer(x);
            is_any = true;
        }
        is_any
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        let at = self.find(|y| x.equals(y));
        if let Some(i) = at {
            self.remove_at(i);
        }
        at.is_some()
    }

    fn remove_if(self: Rc<Self>, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        self.remove_where(test)
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.remove_where(&mut |x| Ok(other.contains(&x)))
            .or_throw()
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.remove_where(&mut |x| Ok(!other.contains(&x)))
            .or_throw()
    }

    fn clear(self: Rc<Self>) {
        self.changed();
        self.places.borrow_mut().fill(None);
        self.size.set(0);
    }

    fn source(self: Rc<Self>) -> Start<T> {
        let source = Streamed {
            heap: self,
            left: None,
        };
        (Box::new(source), Facts::default())
    }

    fn for_each(self: Rc<Self>, action: &mut Action<'_, T>) -> Result<(), Throwable> {
        let (changes, work) = (self.changes.get(), self.arrays.work());
        for i in 0..self.size.get() {
            action(self.seen(&work, i))?;
        }
        if self.changes.get() != changes {
            return Err(concurrent_modification());
        }
        Ok(())
    }
}

/// A stream over the places of the heap.
struct Streamed<T: Object> {
    heap: Rc<Heap<T>>,
    /// The next place, the end and the changes there were by then, since it
    /// was looked at.
    left: Option<(usize, usize, u32)>,
}

impl<T: Object> Streamed<T> {
    fn left(&mut self) -> (usize, usize, u32) {
        let heap = &self.heap;
        *self
            .left
            .get_or_insert_with(|| (0, heap.size.get(), heap.changes.get()))
    }
}

impl<T: Object> Source<T> for Streamed<T> {
    fn size(&mut self) -> Option<i64> {
        let (at, end, _) = self.left();
        Some((end - at) as i64)
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        let (at, end, changes) = self.left();
        self.left = Some((end, end, changes));
        let work = self.heap.arrays.work();
        for i in at..end {
            // A free place says that the queue was changed.
            let Some(x) = self.heap.place(&work, i) else {
                break;
            };
            to(x)?;
        }
        match self.heap.changes.get() == changes {
            true => Ok(()),
            false => Err(concurrent_modification()),
        }
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        let (at, end, changes) = self.left();
        if at >= end {
            return Ok(false);
        }
        self.left = Some((at + 1, end, changes));
        let x = self.heap.at(at);
        let x = x.filter(|_| self.heap.changes.get() == changes);
        to(x.ok_or_else(concurrent_modification)?)?;
        Ok(true)
    }
}

impl<T: Object> QueueOps<T> for Heap<T> {
    fn poll(&self) -> Option<T> {
        let first = self.at(0).filter(|_| self.size.get() > 0)?;
        self.changed();
        let last = self.size.get() - 1;
        self.size.set(last);
        let moved = self.places.borrow_mut()[last].take();
        if let Some(moved) = moved.filter(|_| last > 0) {
            self.sink(0, moved);
        }
        Some(first)
    }

    fn peek(&self) -> Option<T> {
        self.at(0).filter(|_| self.size.get() > 0)
    }
}

/// An iterator over the places. When `remove()` moves the last element to
/// before the place it is at, it gives that one at the end.
struct Places<T: Object> {
    heap: Rc<Heap<T>>,
    at: Cell<usize>,
    last: Cell<Option<usize>>,
    missed: RefCell<VecDeque<T>>,
    missed_last: RefCell<Option<T>>,
    changes: Cell<u32>,
}

impl<T: Object> Places<T> {
    fn check(&self) -> Result<(), Throwable> {
        match self.changes.get() == self.heap.changes.get() {
            true => Ok(()),
            false => Err(concurrent_modification()),
        }
    }
}

impl<T: Object> Iterate<T> for Places<T> {
    fn has_next(&self) -> bool {
        self.at.get() < self.heap.size.get() || !self.missed.borrow().is_empty()
    }

    fn next(&self) -> Result<T, Throwable> {
        self.check()?;
        let at = self.at.get();
        if at < self.heap.size.get() {
            self.last.set(Some(at));
            self.at.set(at + 1);
            return self.heap.at(at).ok_or_else(concurrent_modification);
        }
        let missed = self.missed.borrow_mut().pop_front();
        // Past the end there is nothing left to remove either.
        self.missed_last.replace(missed.clone());
        let missed = missed.ok_or_else(no_such_element)?;
        self.last.set(None);
        Ok(missed)
    }

    fn remove(&self) -> Result<(), Throwable> {
        self.check()?;
        if let Some(last) = self.last.take() {
            match self.heap.remove_at(last) {
                Some(moved) => self.missed.borrow_mut().push_back(moved),
                None => self.at.set(self.at.get() - 1),
            }
        } else {
            let missed = self.missed_last.take().ok_or_else(illegal_state)?;
            if let Some(i) = self.heap.find(|x| x.same(&missed)) {
                self.heap.remove_at(i);
            }
        }
        self.changes.set(self.heap.changes.get());
        Ok(())
    }
}
