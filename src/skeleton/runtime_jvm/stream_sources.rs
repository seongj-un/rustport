//! Where the elements of a stream come from: the collections, arrays,
//! ranges and `iterate`. A collection is looked at when the first element is
//! asked for, and each kind finds out in its own way that it was changed
//! after that.

use std::rc::Rc;

use super::collection::{Action, CollectionOps, each};
use super::entry::Pair;
use super::exceptions::{concurrent_modification, no_such_element};
use super::map::MapOps;
use super::pipeline::{Facts, Pipe, Source, Step, Varied};
use super::{Array, Iterate, Iterator, List, Object, Throwable};

/// A source, and what is known of its elements.
pub(super) type Start<T> = (Box<dyn Source<T>>, Facts);

/// What has an iterator: a collection or a map.
pub(super) trait Walked<T> {
    fn iterator(&self) -> Iterator<T>;

    fn size(&self) -> i32;

    fn varies(&self) -> bool;

    fn in_any_order(&self) -> Vec<T>;
}

pub(super) struct OfCollection<C: ?Sized>(pub(super) Rc<C>);
struct OfMap<M: ?Sized>(Rc<M>);

impl<T: Object, C: CollectionOps<T> + ?Sized> Walked<T> for OfCollection<C> {
    fn iterator(&self) -> Iterator<T> {
        self.0.clone().iterator()
    }

    fn size(&self) -> i32 {
        self.0.size()
    }

    fn varies(&self) -> bool {
        self.0.varies()
    }

    fn in_any_order(&self) -> Vec<T> {
        self.0.clone().in_any_order()
    }
}

impl<K: Object, V: Object, M: MapOps<K, V> + ?Sized> Walked<Rc<Pair<K, V>>> for OfMap<M> {
    fn iterator(&self) -> Iterator<Rc<Pair<K, V>>> {
        self.0.clone().walk()
    }

    fn size(&self) -> i32 {
        self.0.size()
    }

    fn varies(&self) -> bool {
        self.0.varies()
    }

    fn in_any_order(&self) -> Vec<Rc<Pair<K, V>>> {
        self.0.clone().in_any_order()
    }
}

/// The entries of a map by its iterator. Of the facts only `natural` counts:
/// the keys are in natural order.
pub(super) fn of_map<K: Object, V: Object, M: MapOps<K, V> + ?Sized>(
    map: Rc<M>,
) -> Start<Rc<Pair<K, V>>> {
    let facts = key_facts(&*map);
    (Box::new(ByIterator::new(OfMap(map))), facts)
}

pub(super) fn key_facts<K: Object, V: Object, M: MapOps<K, V> + ?Sized>(map: &M) -> Facts {
    Facts {
        natural: matches!(map.order(), Some(None)),
        ..Facts::default()
    }
}

/// A collection by its iterator, which is made when the first element or the
/// size is asked for.
pub(super) struct ByIterator<T, C> {
    of: C,
    /// The iterator, and how many elements there were then.
    made: Option<(Iterator<T>, i64)>,
    any_order: bool,
}

impl<T: Clone + 'static, C: Walked<T>> ByIterator<T, C> {
    pub(super) fn new(of: C) -> ByIterator<T, C> {
        ByIterator {
            of,
            made: None,
            any_order: false,
        }
    }

    fn made(&mut self) -> &(Iterator<T>, i64) {
        let ByIterator {
            of,
            made,
            any_order,
        } = self;
        made.get_or_insert_with(|| {
            let it = match *any_order && of.varies() {
                true => Iterator::new(Listed(Array::from(of.in_any_order()), 0.into())),
                false => of.iterator(),
            };
            (it, i64::from(of.size()))
        })
    }
}

impl<T: Clone + 'static, C: Walked<T>> Source<T> for ByIterator<T, C> {
    fn size(&mut self) -> Option<i64> {
        // Making the iterator of one that varies stops the program.
        if self.made.is_none() && self.of.varies() {
            return Some(i64::from(self.of.size()));
        }
        Some(self.made().1)
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        each(&self.made().0, to)
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        one_of(&self.made().0, to)
    }

    fn in_any_order(&mut self, varied: &Varied) {
        self.any_order = true;
        varied.set(varied.get() || self.of.varies());
    }
}

fn one_of<T>(it: &Iterator<T>, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
    let more = it.has_next();
    if more {
        to(it.next()?)?;
    }
    Ok(more)
}

/// An iterator over elements that are already there.
struct Listed<T>(Array<T>, std::cell::Cell<i32>);

impl<T: Clone> Iterate<T> for Listed<T> {
    fn has_next(&self) -> bool {
        self.1.get() < self.0.length()
    }

    fn next(&self) -> Result<T, Throwable> {
        if !self.has_next() {
            return Err(no_such_element());
        }
        self.0.get(self.1.replace(self.1.get() + 1))
    }
}

/// An iterator that was made with the stream, of no one knows how many
/// elements: the keys of a part of a `TreeMap`.
pub(super) struct OfIterator<T>(pub(super) Iterator<T>);

impl<T> Source<T> for OfIterator<T> {
    fn size(&mut self) -> Option<i64> {
        None
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        each(&self.0, to)
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        one_of(&self.0, to)
    }
}

/// A list by its indexes: a part of a `Stack`.
pub(super) struct ByIndex<T: Object> {
    list: List<T>,
    at: i32,
    /// The end, and the changes the list had when it was looked at.
    end: Option<(i32, u32)>,
}

impl<T: Object> ByIndex<T> {
    pub(super) fn new(list: List<T>) -> ByIndex<T> {
        ByIndex {
            list,
            at: 0,
            end: None,
        }
    }

    fn end(&mut self) -> (i32, u32) {
        let list = &self.list;
        *self
            .end
            .get_or_insert_with(|| (list.size(), list.0.changes()))
    }

    /// A list that became shorter was changed.
    fn get(&self, i: i32) -> Result<T, Throwable> {
        self.list.get(i).map_err(|_| concurrent_modification())
    }

    fn check(&self, changes: u32) -> Step {
        match self.list.0.changes() == changes {
            true => Ok(()),
            false => Err(concurrent_modification()),
        }
    }
}

impl<T: Object> Source<T> for ByIndex<T> {
    fn size(&mut self) -> Option<i64> {
        Some(i64::from(self.end().0 - self.at))
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        let (end, changes) = self.end();
        for i in std::mem::replace(&mut self.at, end)..end {
            to(self.get(i)?)?;
        }
        self.check(changes)
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        let (end, changes) = self.end();
        if self.at >= end {
            return Ok(false);
        }
        self.at += 1;
        to(self.get(self.at - 1)?)?;
        self.check(changes)?;
        Ok(true)
    }
}

/// The places `at..end` of an array, as they are when it comes to them.
pub(super) struct OfArray<T> {
    pub(super) array: Array<T>,
    pub(super) at: i32,
    pub(super) end: i32,
}

impl<T: Clone> Source<T> for OfArray<T> {
    fn size(&mut self) -> Option<i64> {
        Some(i64::from(self.end - self.at))
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        for i in std::mem::replace(&mut self.at, self.end)..self.end {
            to(self.array.get(i)?)?;
        }
        Ok(())
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        if self.at >= self.end {
            return Ok(false);
        }
        self.at += 1;
        to(self.array.get(self.at - 1)?)?;
        Ok(true)
    }
}

/// The element of `Stream.of(x)`. It stays until a call has taken it: after
/// an exception it comes again.
struct One<T>(Option<T>);

impl<T: Clone> Source<T> for One<T> {
    fn size(&mut self) -> Option<i64> {
        Some(i64::from(self.0.is_some()))
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        self.one(to).map(drop)
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        let Some(x) = self.0.clone() else {
            return Ok(false);
        };
        to(x)?;
        self.0 = None;
        Ok(true)
    }
}

/// The numbers from `next` to `last`; none when `next` is past it.
pub(super) struct Range {
    pub(super) next: i64,
    pub(super) last: i64,
}

impl<T: 'static> Source<T> for (Range, fn(i64) -> T) {
    fn size(&mut self) -> Option<i64> {
        let Range { next, last } = self.0;
        match next > last {
            true => Some(0),
            // The JDK does not know a size past the last `long`.
            false => last.checked_sub(next)?.checked_add(1),
        }
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        while self.one(to)? {}
        Ok(())
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        let (Range { next, last }, make) = self;
        let x = *next;
        if x > *last {
            return Ok(false);
        }
        match x.checked_add(1) {
            Some(after) => *next = after,
            // Past the last `long` there is nothing.
            None => (*next, *last) = (0, -1),
        }
        to(make(x))?;
        Ok(true)
    }
}

/// `iterate(seed, has, next)`; without `has` it has no end.
pub(super) struct Iterated<T, H, N> {
    at: At<T>,
    has: Option<H>,
    next: N,
}

/// Where an [`Iterated`] is.
enum At<T> {
    /// At the seed. `None` after it for a `null` that `T` does not have.
    Seed(T, Option<T>),
    After(Option<T>),
    End,
}

impl<T, H, N> Iterated<T, H, N> {
    /// `unset` is what a variable for an element is at first: 0 or `null`.
    pub(super) fn new(seed: T, has: Option<H>, next: N, unset: Option<T>) -> Iterated<T, H, N> {
        let at = At::Seed(seed, unset);
        Iterated { at, has, next }
    }
}

impl<T: Clone, H, N> Source<T> for Iterated<T, H, N>
where
    H: FnMut(T) -> Result<bool, Throwable>,
    N: FnMut(T) -> Result<T, Throwable>,
{
    fn size(&mut self) -> Option<i64> {
        None
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        while self.one(to)? {}
        Ok(())
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        let x = match &self.at {
            At::Seed(x, _) => x.clone(),
            At::After(Some(x)) => (self.next)(x.clone())?,
            At::After(None) => {
                super::unsupported("a Stream.iterate that goes on after its first hasNext threw")
            }
            At::End => return Ok(false),
        };
        if let Some(has) = &mut self.has {
            // When this throws, there is no element that `next` goes on from.
            if let At::Seed(_, unset) = &self.at {
                self.at = At::After(unset.clone());
            }
            if !has(x.clone())? {
                self.at = At::End;
                return Ok(false);
            }
        }
        self.at = At::After(Some(x.clone()));
        to(x)?;
        Ok(true)
    }
}

/// `generate(make)`.
pub(super) struct Generated<F>(pub(super) F);

impl<T, F: FnMut() -> Result<T, Throwable>> Source<T> for Generated<F> {
    fn size(&mut self) -> Option<i64> {
        None
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        loop {
            to((self.0)()?)?;
        }
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        to((self.0)()?)?;
        Ok(true)
    }
}

/// A stream of the elements of an array, as they are when it runs.
pub(super) fn of_array<'a, T: Object>(array: &Array<T>) -> Pipe<'a, T> {
    of_places(array, 0, array.length())
}

/// A stream of the elements that `Stream.of` was given one by one.
pub(super) fn of_given<'a, T: Object>(mut elements: Vec<T>) -> Pipe<'a, T> {
    match elements.len() {
        1 => Pipe::of(One(elements.pop()), Facts::default()),
        _ => of_array(&elements.into()),
    }
}

pub(super) fn of_places<'a, T: Object>(array: &Array<T>, from: i32, to: i32) -> Pipe<'a, T> {
    let source = OfArray {
        array: array.clone(),
        at: from,
        end: to,
    };
    Pipe::of(source, Facts::default())
}

/// What an iterator of Rust gives, which looks at nothing that can change.
struct InTurn<I> {
    of: I,
    size: Option<i64>,
}

impl<I: std::iter::Iterator> Source<I::Item> for InTurn<I> {
    fn size(&mut self) -> Option<i64> {
        self.size
    }

    fn all(&mut self, to: &mut Action<'_, I::Item>) -> Step {
        self.of.by_ref().try_for_each(to)
    }

    fn one(&mut self, to: &mut Action<'_, I::Item>) -> Result<bool, Throwable> {
        let Some(x) = self.of.next() else {
            return Ok(false);
        };
        self.size = self.size.map(|size| size - 1);
        to(x)?;
        Ok(true)
    }
}

/// A stream of what `of` gives. `size` is how many there are, where the JDK
/// knows it.
pub(super) fn in_turn<'a, T: 'static>(
    of: impl std::iter::Iterator<Item = T> + 'a,
    size: Option<i32>,
) -> Pipe<'a, T> {
    let size = size.map(i64::from);
    Pipe::of(InTurn { of, size }, Facts::default())
}
