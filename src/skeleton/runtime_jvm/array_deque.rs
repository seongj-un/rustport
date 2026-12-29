//! `java.util.ArrayDeque`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::array::bad_index;
use super::collection::{Action, CollectionOps, Test};
use super::deque::DequeOps;
use super::exceptions::{concurrent_modification, illegal_state, no_such_element, null_pointer};
use super::past_arrays::{PastArrays, Work};
use super::pipeline::{Facts, Source, Step};
use super::queue::QueueOps;
use super::stream_sources::Start;
use super::{
    Collection, Deque, Iterate, Iterator, Object, OrThrow, Throwable, ToCollection, unsupported,
};

/// Makes a `Deque<T>`: `ArrayDeque::new()`. It holds no `null`.
pub struct ArrayDeque;

#[allow(clippy::new_ret_no_self)]
impl ArrayDeque {
    /// `new ArrayDeque<>()`.
    pub fn new<T: Object>() -> Deque<T> {
        Deque(Rc::new(Ring::new(16)))
    }

    /// `new ArrayDeque<>(elements)`: room for so many.
    pub fn with_capacity<T: Object>(elements: i32) -> Deque<T> {
        Deque(Rc::new(Ring::new(elements)))
    }

    /// `new ArrayDeque<>(c)`.
    pub fn from<T: Object>(c: &impl ToCollection<T>) -> Deque<T> {
        let c = c.to_collection();
        let ring = Ring::new(c.size());
        ring.add_each(&c);
        Deque(Rc::new(ring))
    }
}

/// The places of an array in a ring: the elements are from `head` to before
/// `tail`, which is always free. An iterator is a place in the array, so
/// where the elements are and when the array grows shows when the deque is
/// changed while something walks over it.
struct Ring<T> {
    places: RefCell<Vec<Option<T>>>,
    head: Cell<usize>,
    tail: Cell<usize>,
    arrays: PastArrays<Vec<Option<T>>>,
}

impl<T: Object> Ring<T> {
    fn new(elements: i32) -> Ring<T> {
        let places = elements.max(0) as usize + 1;
        Ring {
            places: RefCell::new(vec![None; places]),
            head: Cell::new(0),
            tail: Cell::new(0),
            arrays: PastArrays::default(),
        }
    }

    fn capacity(&self) -> usize {
        self.places.borrow().len()
    }

    /// How many places it is from `from` on to `to`.
    fn distance(&self, from: usize, to: usize) -> usize {
        match to >= from {
            true => to - from,
            false => to + self.capacity() - from,
        }
    }

    fn after(&self, i: usize) -> usize {
        match i + 1 == self.capacity() {
            true => 0,
            false => i + 1,
        }
    }

    fn before(&self, i: usize) -> usize {
        i.checked_sub(1).unwrap_or(self.capacity() - 1)
    }

    fn len(&self) -> usize {
        self.distance(self.head.get(), self.tail.get())
    }

    fn at(&self, i: usize) -> Option<T> {
        self.places.borrow().get(i).cloned().flatten()
    }

    fn put(&self, i: usize, x: Option<T>) {
        self.places.borrow_mut()[i] = x;
    }

    /// Makes the array longer by `needed` places or more.
    fn grow(&self, needed: usize) {
        let old = self.capacity();
        let more = if old < 64 { old + 2 } else { old / 2 };
        let more = more.max(needed);
        self.arrays.replaced(|| self.places.borrow().clone());
        let (head, tail) = (self.head.get(), self.tail.get());
        let mut places = self.places.borrow_mut();
        // The elements at the end of the array stay at its end.
        let wrapped = tail < head || tail == head && places[head].is_some();
        let at = if wrapped { head } else { old };
        places.splice(at..at, std::iter::repeat_n(None, more));
        if wrapped {
            self.head.set(head + more);
        }
    }

    fn add_last(&self, x: T) {
        if x.is_null() {
            null_pointer();
        }
        self.put(self.tail.get(), Some(x));
        self.tail.set(self.after(self.tail.get()));
        if self.tail.get() == self.head.get() {
            self.grow(1);
        }
    }

    /// `addAll`.
    fn add_each(&self, other: &Collection<T>) {
        let needed = self.len() + other.size() as usize + 1;
        if needed > self.capacity() {
            self.grow(needed - self.capacity());
        }
        let add = &mut |x| {
            self.add_last(x);
            Ok(())
        };
        other.0.clone().for_each(add).or_throw();
    }

    /// Takes out the element at `i`. The elements on the side with fewer of
    /// them close the gap; whether they are those after it.
    fn delete(&self, i: usize) -> bool {
        if self.at(i).is_none() {
            unsupported("remove() of an iterator when its element left the deque");
        }
        let (front, back) = (
            self.distance(self.head.get(), i),
            self.distance(i, self.tail.get()) - 1,
        );
        let mut gap = i;
        if front < back {
            for _ in 0..front {
                let from = self.before(gap);
                self.put(gap, self.at(from));
                gap = from;
            }
            self.put(gap, None);
            self.head.set(self.after(gap));
            return false;
        }
        for _ in 0..back {
            let from = self.after(gap);
            self.put(gap, self.at(from));
            gap = from;
        }
        self.put(gap, None);
        self.tail.set(gap);
        true
    }

    /// The place of the first element that equals `x`.
    fn find(&self, x: &T) -> Option<usize> {
        if x.is_null() {
            return None;
        }
        let mut i = self.head.get();
        let end = self.tail.get();
        while i != end {
            if self.at(i).is_some_and(|y| x.equals(&y)) {
                return Some(i);
            }
            i = self.after(i);
        }
        None
    }

    /// What is at `i` of the array that a method works with.
    fn seen(&self, work: &Work<'_, Vec<Option<T>>>, i: usize) -> T {
        let x = match work.is_current() {
            true => self.at(i),
            false => work.past(|places| places[i].clone()).flatten(),
        };
        x.or_else(T::null)
            .unwrap_or_else(|| super::unsupported("the null in a place that has no element"))
    }

    /// The places from `from` on to the end as they are now.
    fn places(&self, from: usize) -> Vec<usize> {
        self.places_to(from, self.tail.get())
    }

    fn places_to(&self, from: usize, to: usize) -> Vec<usize> {
        let mut places = Vec::new();
        let mut i = from;
        while i != to {
            places.push(i);
            i = self.after(i);
        }
        places
    }

    /// `removeIf`. The elements are tested first, then the ones that stay
    /// are moved together. At the first that goes the JDK looks again at how
    /// many there are.
    fn remove_where(&self, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        let (places, work) = (self.places(self.head.get()), self.arrays.work());
        let end = self.tail.get();
        for i in places {
            if test(self.seen(&work, i))? {
                self.remove_from(i, test)?;
                return Ok(true);
            }
        }
        if end != self.tail.get() {
            return Err(concurrent_modification());
        }
        Ok(false)
    }

    /// Takes out the element at `first` and those after it that `test` is
    /// true for.
    fn remove_from(&self, first: usize, test: &mut Test<'_, T>) -> Result<(), Throwable> {
        let (places, work) = (self.places(first), self.arrays.work());
        let end = self.tail.get();
        if places.is_empty() {
            return Err(bad_index(0, 0));
        }
        let mut staying = Vec::new();
        for i in &places[1..] {
            if !test(self.seen(&work, *i))? {
                staying.push(*i);
            }
        }
        if work.is_current() {
            for (to, from) in places.iter().zip(&staying) {
                self.put(*to, self.at(*from));
            }
        }
        if end != self.tail.get() {
            return Err(concurrent_modification());
        }
        if !work.is_current() {
            unsupported("removeIf of a deque that grows at its front in the test");
        }
        for i in &places[staying.len()..] {
            self.put(*i, None);
        }
        self.tail.set(places[staying.len()]);
        Ok(())
    }
}

impl<T: Object> CollectionOps<T> for Ring<T> {
    fn class_name(&self) -> &'static str {
        "java.util.ArrayDeque"
    }

    fn size(&self) -> i32 {
        self.len() as i32
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        Iterator::new(Places::new(self, false))
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        let places = self.places(self.head.get());
        let at = |i| self.at(i).or_else(T::null);
        places.into_iter().filter_map(at).collect()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.find(x).is_some()
    }

    fn add(self: Rc<Self>, x: T) -> bool {
        self.add_last(x);
        true
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        let size = self.len();
        self.add_each(other);
        self.len() > size
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        let at = self.find(x);
        if let Some(i) = at {
            self.delete(i);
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
        self.places.borrow_mut().fill(None);
        self.head.set(0);
        self.tail.set(0);
    }

    fn source(self: Rc<Self>) -> Start<T> {
        let source = Streamed {
            ring: self,
            left: None,
        };
        (Box::new(source), Facts::default())
    }

    fn for_each(self: Rc<Self>, action: &mut Action<'_, T>) -> Result<(), Throwable> {
        let (places, work) = (self.places(self.head.get()), self.arrays.work());
        let end = self.tail.get();
        for i in places {
            action(self.seen(&work, i))?;
        }
        if end != self.tail.get() {
            return Err(concurrent_modification());
        }
        Ok(())
    }
}

impl<T: Object> QueueOps<T> for Ring<T> {
    fn poll(&self) -> Option<T> {
        let first = self.peek()?;
        self.put(self.head.get(), None);
        self.head.set(self.after(self.head.get()));
        Some(first)
    }

    fn peek(&self) -> Option<T> {
        self.at(self.head.get())
    }
}

impl<T: Object> DequeOps<T> for Ring<T> {
    fn add_first(&self, x: T) {
        if x.is_null() {
            null_pointer();
        }
        self.head.set(self.before(self.head.get()));
        self.put(self.head.get(), Some(x));
        if self.head.get() == self.tail.get() {
            self.grow(1);
        }
    }

    fn poll_last(&self) -> Option<T> {
        let last = self.peek_last()?;
        self.tail.set(self.before(self.tail.get()));
        self.put(self.tail.get(), None);
        Some(last)
    }

    fn peek_last(&self) -> Option<T> {
        self.at(self.before(self.tail.get()))
    }

    fn descending_iterator(self: Rc<Self>) -> Iterator<T> {
        Iterator::new(Places::new(self, true))
    }
}

/// A stream over the places. It sees a change only where it meets a free
/// place.
struct Streamed<T> {
    ring: Rc<Ring<T>>,
    /// The next place and the end, since it was looked at.
    left: Option<(usize, usize)>,
}

impl<T: Object> Streamed<T> {
    fn left(&mut self) -> (usize, usize) {
        let ring = &self.ring;
        *self
            .left
            .get_or_insert_with(|| (ring.head.get(), ring.tail.get()))
    }
}

impl<T: Object> Source<T> for Streamed<T> {
    fn size(&mut self) -> Option<i64> {
        let (at, end) = self.left();
        Some(self.ring.distance(at, end) as i64)
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        let (at, end) = self.left();
        self.left = Some((end, end));
        let (places, work) = (self.ring.places_to(at, end), self.ring.arrays.work());
        let is_free = |i: Option<&usize>| i.is_some_and(|i| self.ring.at(*i).is_none());
        if is_free(places.first()) || is_free(places.last()) {
            return Err(concurrent_modification());
        }
        for i in places {
            to(self.ring.seen(&work, i))?;
        }
        Ok(())
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        let (at, end) = self.left();
        if at == end {
            return Ok(false);
        }
        let x = self.ring.at(at).ok_or_else(concurrent_modification)?;
        self.left = Some((self.ring.after(at), end));
        to(x)?;
        Ok(true)
    }
}

/// An iterator over the places, forwards or `back`wards. It knows how many
/// elements there were, and sees a change only where it meets a free place.
struct Places<T> {
    ring: Rc<Ring<T>>,
    back: bool,
    at: Cell<usize>,
    left: Cell<usize>,
    last: Cell<Option<usize>>,
}

impl<T: Object> Places<T> {
    fn new(ring: Rc<Ring<T>>, back: bool) -> Places<T> {
        let at = match back {
            true => ring.before(ring.tail.get()),
            false => ring.head.get(),
        };
        Places {
            back,
            at: Cell::new(at),
            left: Cell::new(ring.len()),
            last: Cell::new(None),
            ring,
        }
    }
}

impl<T: Object> Iterate<T> for Places<T> {
    fn has_next(&self) -> bool {
        self.left.get() > 0
    }

    fn next(&self) -> Result<T, Throwable> {
        if self.left.get() == 0 {
            return Err(no_such_element());
        }
        let at = self.at.get();
        let x = self.ring.at(at).ok_or_else(concurrent_modification)?;
        self.last.set(Some(at));
        self.at.set(match self.back {
            true => self.ring.before(at),
            false => self.ring.after(at),
        });
        self.left.set(self.left.get() - 1);
        Ok(x)
    }

    fn remove(&self) -> Result<(), Throwable> {
        let last = self.last.take().ok_or_else(illegal_state)?;
        let from_after = self.ring.delete(last);
        if from_after && !self.back {
            self.at.set(self.ring.before(self.at.get()));
        } else if !from_after && self.back {
            self.at.set(self.ring.after(self.at.get()));
        }
        Ok(())
    }
}
