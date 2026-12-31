//! What the operations of a stream do with each element.

use std::cell::{Cell, RefCell};

use super::exceptions::illegal_argument;
use super::object::told_apart;
use super::pipeline::{
    Closing, Facts, How, LONGEST, Link, Order, Pipe, Rules, Sink, Size, Step, Varied, check_length,
};
use super::{Comparator, HashMap, Map, Object, Throwable, sorting, unsupported};

/// An operation that looks at one element at a time. Its step hands on what
/// becomes of the element, and says whether it takes more.
struct Through<F> {
    step: F,
}

struct ThroughSink<'s, B, F> {
    next: Box<dyn Sink<B> + 's>,
    step: F,
    full: bool,
    size: Size,
}

impl<A: 'static, B: 'static, F> Link<A, B> for Through<F>
where
    F: FnMut(A, &mut dyn Sink<B>) -> Result<bool, Throwable>,
{
    fn link<'s>(
        self,
        next: Box<dyn Sink<B> + 's>,
        size: Size,
        _how: &How,
        _varied: &Varied,
    ) -> Box<dyn Sink<A> + 's>
    where
        Self: 's,
    {
        Box::new(ThroughSink {
            next,
            step: self.step,
            full: false,
            size,
        })
    }
}

impl<A, B, F> Sink<A> for ThroughSink<'_, B, F>
where
    F: FnMut(A, &mut dyn Sink<B>) -> Result<bool, Throwable>,
{
    fn begin(&mut self, size: Option<i64>) -> Step {
        self.next.begin(self.size.after(size))
    }

    fn uncounted(&mut self) {
        self.next.uncounted();
    }

    fn accept(&mut self, x: A) -> Step {
        if !self.full {
            self.full = !(self.step)(x, &mut *self.next)?;
        }
        Ok(())
    }

    fn end(&mut self) -> Step {
        self.next.end()
    }

    fn done(&mut self) -> bool {
        self.full || self.next.done()
    }
}

/// An operation with nothing to do: the elements are in order already.
struct Nothing;

impl<A: 'static> Link<A, A> for Nothing {
    fn link<'s>(
        self,
        mut next: Box<dyn Sink<A> + 's>,
        size: Size,
        _how: &How,
        _varied: &Varied,
    ) -> Box<dyn Sink<A> + 's>
    where
        Self: 's,
    {
        if let Size::Unknown = size {
            next.uncounted();
        }
        next
    }
}

impl<'a, T: Object> Pipe<'a, T> {
    /// An operation that keeps the order and is done with an element before
    /// the next one comes.
    fn through<B: 'static>(
        &self,
        facts: Facts,
        size: Size,
        order: Order,
        step: impl FnMut(T, &mut dyn Sink<B>) -> Result<bool, Throwable> + 'a,
    ) -> Pipe<'a, B> {
        self.then(Rules { facts, size, order }, Through { step })
    }

    pub(super) fn map<B: 'static>(
        &self,
        mut change: impl FnMut(T) -> Result<B, Throwable> + 'a,
    ) -> Pipe<'a, B> {
        self.through(Facts::default(), Size::Same, Order::Kept, move |x, next| {
            next.accept(change(x)?).map(|()| true)
        })
    }

    /// The same elements as another type: `boxed()`, `asLongStream()`.
    pub(super) fn cast<B: 'static>(&self, cast: fn(T) -> B) -> Pipe<'a, B> {
        self.cast_with(self.facts(), cast)
    }

    /// The same for a type that has fewer values, in the same order:
    /// elements that differ may be equal after it.
    pub(super) fn cast_to_fewer<B: 'static>(&self, cast: fn(T) -> B) -> Pipe<'a, B> {
        let facts = Facts {
            distinct: false,
            ..self.facts()
        };
        self.cast_with(facts, cast)
    }

    fn cast_with<B: 'static>(&self, facts: Facts, cast: fn(T) -> B) -> Pipe<'a, B> {
        self.through(facts, Size::Same, Order::Kept, move |x, next| {
            next.accept(cast(x)).map(|()| true)
        })
    }

    pub(super) fn filter(
        &self,
        mut test: impl FnMut(T) -> Result<bool, Throwable> + 'a,
    ) -> Pipe<'a, T> {
        self.through(self.facts(), Size::Unknown, Order::Kept, move |x, next| {
            if test(x.clone())? {
                next.accept(x)?;
            }
            Ok(true)
        })
    }

    pub(super) fn peek(&self, mut action: impl FnMut(T) -> Step + 'a) -> Pipe<'a, T> {
        self.through(self.facts(), Size::Same, Order::Matters, move |x, next| {
            action(x.clone())?;
            next.accept(x).map(|()| true)
        })
    }

    pub(super) fn take_while(
        &self,
        mut test: impl FnMut(T) -> Result<bool, Throwable> + 'a,
    ) -> Pipe<'a, T> {
        let facts = Facts {
            short: true,
            ..self.facts()
        };
        self.through(facts, Size::Unknown, Order::Matters, move |x, next| {
            let more = test(x.clone())?;
            if more {
                next.accept(x)?;
            }
            Ok(more)
        })
    }

    pub(super) fn drop_while(
        &self,
        mut test: impl FnMut(T) -> Result<bool, Throwable> + 'a,
    ) -> Pipe<'a, T> {
        let mut dropping = true;
        let step = move |x: T, next: &mut dyn Sink<T>| {
            dropping = dropping && test(x.clone())?;
            if !dropping {
                next.accept(x)?;
            }
            Ok(true)
        };
        self.through(self.facts(), Size::Unknown, Order::Matters, step)
    }

    /// `skip` and `limit`: `IllegalArgumentException: -1` for a negative
    /// number, which leaves the stream unused.
    pub(super) fn slice(&self, skip: i64, limit: Option<i64>) -> Result<Pipe<'a, T>, Throwable> {
        if let Some(n) = [skip, limit.unwrap_or(0)].into_iter().find(|n| *n < 0) {
            return Err(illegal_argument(n.to_string()));
        }
        if skip == 0 && limit.is_none() {
            return Ok(self.clone());
        }
        let facts = Facts {
            short: limit.is_some(),
            ..self.facts()
        };
        let rules = Rules {
            facts,
            size: Size::Slice { skip, limit },
            order: Order::Matters,
        };
        Ok(self.then(rules, Slice { skip, limit }))
    }

    pub(super) fn flat_map<B: 'static>(
        &self,
        change: impl FnMut(T) -> Result<Pipe<'a, B>, Throwable> + 'a,
    ) -> Pipe<'a, B> {
        let rules = Rules {
            facts: Facts::default(),
            size: Size::Unknown,
            order: Order::Kept,
        };
        self.then(rules, Flat(change))
    }

    /// `sorted()`, or `sorted(by)`.
    pub(super) fn sorted(&self, by: Option<&Comparator<T>>) -> Pipe<'a, T> {
        self.sorted_within(by, LONGEST)
    }

    /// The same where an array is shorter than `longest`.
    pub(super) fn sorted_within(&self, by: Option<&Comparator<T>>, longest: i64) -> Pipe<'a, T> {
        let facts = self.facts();
        let is_sorted = facts.natural && by.is_none();
        let rules = Rules {
            facts: Facts {
                natural: by.is_none(),
                ..facts
            },
            size: Size::Same,
            order: match is_sorted {
                true => Order::Kept,
                false => Order::New,
            },
        };
        match is_sorted {
            true => self.then(rules, Nothing),
            false => {
                let by = by.map_or_else(Comparator::natural_order, Comparator::clone);
                self.then(rules, Sort { by, longest })
            }
        }
    }

    pub(super) fn distinct(&self) -> Pipe<'a, T> {
        let facts = self.facts();
        let rules = Rules {
            facts: Facts {
                distinct: true,
                ..facts
            },
            size: Size::Unknown,
            order: Order::Kept,
        };
        if facts.distinct {
            return self.then(rules, Nothing);
        }
        let natural = facts.natural;
        self.then(rules, Distinct { natural })
    }
}

/// `distinct()`.
struct Distinct {
    /// Equal ones come one after the other.
    natural: bool,
}

struct DistinctSink<'s, T: Object> {
    next: Box<dyn Sink<T> + 's>,
    natural: bool,
    /// The one before, in natural order.
    last: Option<T>,
    /// All so far, in any other, and whether `null` was one.
    seen: Option<Map<T, T>>,
    null: bool,
    varied: Varied,
}

impl<T: Object> Link<T, T> for Distinct {
    fn link<'s>(
        self,
        next: Box<dyn Sink<T> + 's>,
        _size: Size,
        _how: &How,
        varied: &Varied,
    ) -> Box<dyn Sink<T> + 's>
    where
        Self: 's,
    {
        Box::new(DistinctSink {
            next,
            natural: self.natural,
            last: None,
            seen: None,
            null: false,
            varied: varied.clone(),
        })
    }
}

impl<T: Object> Sink<T> for DistinctSink<'_, T> {
    fn begin(&mut self, _size: Option<i64>) -> Step {
        // A `sorted()` before it that goes on after an exception begins again.
        (self.last, self.seen, self.null) = (None, None, false);
        self.next.begin(None)
    }

    fn accept(&mut self, x: T) -> Step {
        let there = match self.natural {
            true => self
                .last
                .as_ref()
                .filter(|last| is_again(&x, last))
                .cloned(),
            // As a value `null` would be none.
            false if x.is_null() => std::mem::replace(&mut self.null, true).then(|| x.clone()),
            false => {
                let seen = self.seen.get_or_insert_with(HashMap::new);
                seen.put_if_absent(x.clone(), x.clone())
            }
        };
        if let Some(there) = there {
            // The first of them stays, and the program sees which one it is.
            if self.varied.get() && told_apart(&x.to_v(), &there.to_v()) {
                unsupported(TIE);
            }
            return Ok(());
        }
        if self.natural {
            self.last = Some(x.clone());
        }
        self.next.accept(x)
    }

    fn end(&mut self) -> Step {
        self.next.end()
    }

    fn done(&mut self) -> bool {
        self.next.done()
    }
}

fn is_again<T: Object>(x: &T, last: &T) -> bool {
    match (x.is_null(), last.is_null()) {
        (false, false) => x.equals(last),
        (x, last) => x && last,
    }
}

/// `skip` and `limit`.
struct Slice {
    skip: i64,
    limit: Option<i64>,
}

/// It counts an element before it hands it on: one that ends in an exception
/// counts too, for an iterator that is asked again.
struct SliceSink<'s, T> {
    next: Box<dyn Sink<T> + 's>,
    skip: i64,
    /// How many more it leaves out.
    out: i64,
    /// How many more it takes.
    left: Option<i64>,
}

impl<T: 'static> Link<T, T> for Slice {
    fn link<'s>(
        self,
        next: Box<dyn Sink<T> + 's>,
        _size: Size,
        _how: &How,
        _varied: &Varied,
    ) -> Box<dyn Sink<T> + 's>
    where
        Self: 's,
    {
        Box::new(SliceSink {
            next,
            skip: self.skip,
            out: self.skip,
            left: self.limit,
        })
    }
}

impl<T> Sink<T> for SliceSink<'_, T> {
    fn begin(&mut self, size: Option<i64>) -> Step {
        let (skip, limit) = (self.skip, self.left);
        self.next.begin(Size::Slice { skip, limit }.after(size))
    }

    fn uncounted(&mut self) {
        self.next.uncounted();
    }

    fn accept(&mut self, x: T) -> Step {
        if self.out > 0 {
            self.out -= 1;
            return Ok(());
        }
        match &mut self.left {
            Some(0) => return Ok(()),
            Some(left) => *left -= 1,
            None => {}
        }
        self.next.accept(x)
    }

    fn end(&mut self) -> Step {
        self.next.end()
    }

    fn done(&mut self) -> bool {
        self.left == Some(0) || self.next.done()
    }
}

/// `flatMap(change)`.
struct Flat<F>(F);

struct FlatSink<'s, B, F> {
    next: Box<dyn Sink<B> + 's>,
    change: F,
    how: How,
    done: bool,
}

impl<'a, A: 'static, B: 'static, F> Link<A, B> for Flat<F>
where
    F: FnMut(A) -> Result<Pipe<'a, B>, Throwable>,
{
    fn link<'s>(
        self,
        next: Box<dyn Sink<B> + 's>,
        _size: Size,
        how: &How,
        _varied: &Varied,
    ) -> Box<dyn Sink<A> + 's>
    where
        Self: 's,
    {
        Box::new(FlatSink {
            next,
            change: self.0,
            how: how.clone(),
            done: false,
        })
    }
}

impl<'a, A, B: 'static, F> Sink<A> for FlatSink<'_, B, F>
where
    F: FnMut(A) -> Result<Pipe<'a, B>, Throwable>,
{
    fn begin(&mut self, _size: Option<i64>) -> Step {
        self.next.begin(None)
    }

    fn accept(&mut self, x: A) -> Step {
        let inner = Closing((self.change)(x)?);
        let FlatSink {
            next, how, done, ..
        } = self;
        if !how.short {
            return inner.0.each(how, |x| next.accept(x));
        }
        inner.0.until(how, |x| {
            if !*done {
                next.accept(x)?;
                *done = next.done();
            }
            Ok(*done)
        })
    }

    fn end(&mut self) -> Step {
        self.next.end()
    }

    fn done(&mut self) -> bool {
        self.done = self.done || self.next.done();
        self.done
    }
}

/// `sorted(by)`: keeps all elements until the last one came.
struct Sort<T: Object> {
    by: Comparator<T>,
    longest: i64,
}

struct SortSink<'s, T: Object> {
    next: Box<dyn Sink<T> + 's>,
    by: Comparator<T>,
    kept: RefCell<Vec<T>>,
    /// Whether the JDK has a list and not an array, whatever `begin` says.
    listed: bool,
    /// The length of the array, when it is known.
    size: Option<i64>,
    /// The place in that array for the next one. The JDK goes on there also
    /// when it begins again, which then ends in an exception.
    at: i64,
    longest: i64,
    /// Whether the source ever asked if this is done: then the next sinks
    /// are asked too.
    asked: bool,
    /// Whether the elements came in an order that changes from run to run.
    varied: Varied,
    how: How,
}

impl<T: Object> Link<T, T> for Sort<T> {
    fn link<'s>(
        self,
        next: Box<dyn Sink<T> + 's>,
        _size: Size,
        how: &How,
        varied: &Varied,
    ) -> Box<dyn Sink<T> + 's>
    where
        Self: 's,
    {
        Box::new(SortSink {
            next,
            by: self.by,
            kept: RefCell::default(),
            listed: false,
            size: None,
            at: 0,
            longest: self.longest,
            asked: false,
            varied: varied.clone(),
            how: how.clone(),
        })
    }
}

impl<T: Object> Sink<T> for SortSink<'_, T> {
    fn begin(&mut self, size: Option<i64>) -> Step {
        if size.is_some_and(|size| size >= self.longest) {
            return Err(illegal_argument("Stream size exceeds max array size"));
        }
        self.size = size.filter(|_| !self.listed);
        // A `sorted()` before it that goes on after an exception begins again.
        self.kept.take();
        Ok(())
    }

    fn uncounted(&mut self) {
        self.listed = true;
    }

    fn accept(&mut self, x: T) -> Step {
        if let Some(size) = self.size {
            let at = self.at;
            self.at += 1;
            if at >= size {
                return Err(super::array::bad_index(at as i32, size as usize));
            }
        }
        let kept = &mut *self.kept.borrow_mut();
        kept.push(x);
        check_length(kept.len() as i64, self.longest)
    }

    /// An iterator asks for it again after an exception of what comes next,
    /// also one that no `Result` carries: then all elements go there again.
    fn end(&mut self) -> Step {
        if self.size.is_some_and(|size| self.at > size) {
            return Err(super::array_list::out_of_range(&self.at.to_string()));
        }
        let n = self.kept.borrow().len();
        sorting::sort(&self.kept, 0, n, Some(&self.by), &|| ());
        self.give(n)?;
        self.kept.take();
        Ok(())
    }

    fn done(&mut self) -> bool {
        self.asked = true;
        false
    }
}

impl<T: Object> SortSink<'_, T> {
    fn give(&mut self, n: usize) -> Step {
        if self.varied.get() {
            let is_tie = |two: &[T]| is_tie(self.by.compare(&two[0], &two[1]), &two[0], &two[1]);
            if self.kept.borrow().windows(2).any(is_tie) {
                match self.how.any_order {
                    true => self.how.varied.set(true),
                    false => unsupported(TIE),
                }
            }
        }
        // Where their number was not known at first, a `sorted()` behind this
        // one has a list in the JDK too, not an array.
        self.next.begin(self.size.map(|_| n as i64))?;
        for i in 0..n {
            if self.asked && self.next.done() {
                break;
            }
            let x = self.kept.borrow()[i].clone();
            self.next.accept(x)?;
        }
        self.next.end()
    }
}

/// Whether a comparator takes two elements for equal that the program can
/// tell apart: in a source without a fixed order it changes from run to run
/// which of them is the first.
fn is_tie<T: Object>(order: i32, a: &T, b: &T) -> bool {
    order == 0 && told_apart(&a.to_v(), &b.to_v())
}

const TIE: &str = "the order of equal elements of a Set or Map without a fixed order";

/// The better of two elements: the first one where `keeps` is true of their
/// order.
pub(super) fn better<T: Object>(
    by: &Comparator<T>,
    keeps: fn(i32) -> bool,
    varied: &Varied,
    (a, b): (T, T),
) -> T {
    let order = by.compare(&a, &b);
    if varied.get() && is_tie(order, &a, &b) {
        unsupported(TIE);
    }
    if keeps(order) { a } else { b }
}

// ------------------------------------------------- the last operation

impl<T: Object> Pipe<'_, T> {
    /// `max(by)`, or `min(by)`: `keeps` says from the order of the one so far
    /// and the next element whether the first of them stays.
    pub(super) fn best(
        &self,
        by: &Comparator<T>,
        keeps: fn(i32) -> bool,
    ) -> Result<Option<T>, Throwable> {
        let how = How::in_any_order();
        let mut best: Option<T> = None;
        self.each(&how, |x| {
            best = Some(match best.take() {
                None => x,
                Some(so_far) => better(by, keeps, &how.varied, (so_far, x)),
            });
            Ok(())
        })?;
        Ok(best)
    }

    /// The first element.
    pub(super) fn first(&self) -> Result<Option<T>, Throwable> {
        let mut first = None;
        self.until(&How::default(), |x| {
            first = Some(x);
            Ok(true)
        })?;
        Ok(first)
    }

    /// `anyMatch`; `allMatch` and `noneMatch` ask it whether one is not as it
    /// should be.
    pub(super) fn any(
        &self,
        mut test: impl FnMut(T) -> Result<bool, Throwable>,
    ) -> Result<bool, Throwable> {
        let found = Cell::new(false);
        self.until(&How::in_any_order(), |x| {
            found.set(test(x)?);
            Ok(found.get())
        })?;
        Ok(found.get())
    }

    /// `reduce(first, op)`, also to another type.
    pub(super) fn fold<R>(
        &self,
        first: R,
        mut op: impl FnMut(R, T) -> Result<R, Throwable>,
    ) -> Result<R, Throwable> {
        let mut so_far = Some(first);
        self.each(&How::default(), |x| {
            if let Some(y) = so_far.take() {
                so_far = Some(op(y, x)?);
            }
            Ok(())
        })?;
        so_far.ok_or_else(super::exceptions::illegal_state)
    }

    /// `reduce(op)`.
    pub(super) fn reduce(
        &self,
        mut op: impl FnMut(T, T) -> Result<T, Throwable>,
    ) -> Result<Option<T>, Throwable> {
        self.fold(None, |so_far: Option<T>, x| {
            Ok(Some(match so_far {
                None => x,
                Some(so_far) => op(so_far, x)?,
            }))
        })
    }
}

/// The handle all kinds of streams are: what they do in the same way.
macro_rules! stream_handle {
    ($stream:ident, [$($param:ident)?], $t:ty, $unset:expr) => {
        impl<$($param: Object)?> Clone for $stream<'_, $($param)?> {
            fn clone(&self) -> Self {
                $stream(self.0.clone())
            }
        }

        impl<'a, $($param: Object)?> $stream<'a, $($param)?> {
            /// `s.filter(test)`: `s.filter(|x| Ok(x > 0))`.
            pub fn filter(
                &self,
                test: impl FnMut($t) -> Result<bool, super::Throwable> + 'a,
            ) -> $stream<'a, $($param)?> {
                $stream(self.0.filter(test))
            }

            /// `s.peek(action)`: `s.peek(|x| { ..; Ok(()) })`.
            pub fn peek(
                &self,
                action: impl FnMut($t) -> Result<(), super::Throwable> + 'a,
            ) -> $stream<'a, $($param)?> {
                $stream(self.0.peek(action))
            }

            /// `s.sorted()`: in natural order.
            pub fn sorted(&self) -> $stream<'a, $($param)?> {
                $stream(self.0.sorted(None))
            }

            /// `s.limit(n)`: `IllegalArgumentException: -1` for a negative
            /// one.
            pub fn limit(&self, n: i64) -> Result<$stream<'a, $($param)?>, super::Throwable> {
                Ok($stream(self.0.slice(0, Some(n))?))
            }

            /// `s.skip(n)`: `IllegalArgumentException: -1` for a negative
            /// one.
            pub fn skip(&self, n: i64) -> Result<$stream<'a, $($param)?>, super::Throwable> {
                Ok($stream(self.0.slice(n, None)?))
            }

            /// `s.takeWhile(test)`.
            pub fn take_while(
                &self,
                test: impl FnMut($t) -> Result<bool, super::Throwable> + 'a,
            ) -> $stream<'a, $($param)?> {
                $stream(self.0.take_while(test))
            }

            /// `s.dropWhile(test)`.
            pub fn drop_while(
                &self,
                test: impl FnMut($t) -> Result<bool, super::Throwable> + 'a,
            ) -> $stream<'a, $($param)?> {
                $stream(self.0.drop_while(test))
            }

            /// `s.forEach(action)`: `s.for_each(|x| { ..; Ok(()) })?`.
            pub fn for_each(
                &self,
                action: impl FnMut($t) -> Result<(), super::Throwable>,
            ) -> Result<(), super::Throwable> {
                self.0.each(&super::pipeline::How::default(), action)
            }

            /// `s.forEachOrdered(action)`.
            pub fn for_each_ordered(
                &self,
                action: impl FnMut($t) -> Result<(), super::Throwable>,
            ) -> Result<(), super::Throwable> {
                self.for_each(action)
            }

            /// `s.count()`. As in the JDK the closures of the stream are not
            /// called when the number is known without them:
            /// `list.stream().map(f).count()`.
            pub fn count(&self) -> Result<i64, super::Throwable> {
                self.0.count()
            }

            /// `s.anyMatch(test)`.
            pub fn any_match(
                &self,
                test: impl FnMut($t) -> Result<bool, super::Throwable>,
            ) -> Result<bool, super::Throwable> {
                self.0.any(test)
            }

            /// `s.allMatch(test)`.
            pub fn all_match(
                &self,
                mut test: impl FnMut($t) -> Result<bool, super::Throwable>,
            ) -> Result<bool, super::Throwable> {
                Ok(!self.0.any(|x| Ok(!test(x)?))?)
            }

            /// `s.noneMatch(test)`.
            pub fn none_match(
                &self,
                test: impl FnMut($t) -> Result<bool, super::Throwable>,
            ) -> Result<bool, super::Throwable> {
                Ok(!self.0.any(test)?)
            }

            /// `s.reduce(first, op)`: `s.reduce(0, |a, b| Ok(a + b))?`.
            pub fn reduce(
                &self,
                first: $t,
                op: impl FnMut($t, $t) -> Result<$t, super::Throwable>,
            ) -> Result<$t, super::Throwable> {
                self.0.fold(first, op)
            }

            /// `s.toArray()`, `s.toArray(T[]::new)`.
            pub fn to_array(&self) -> Result<super::Array<$t>, super::Throwable> {
                Ok(self.0.to_vec()?.into())
            }

            /// `s.close()`.
            pub fn close(&self) {
                self.0.close();
            }

            /// `s == other`: the same stream.
            pub fn same(&self, other: &$stream<'_, $($param)?>) -> bool {
                self.0.same(&other.0)
            }

            /// `Stream.concat(a, b)`. The numbers of elements are looked at
            /// here, the elements when the last operation asks for them.
            pub fn concat(
                a: &$stream<'a, $($param)?>,
                b: &$stream<'a, $($param)?>,
            ) -> $stream<'a, $($param)?> {
                $stream(a.0.concat(&b.0))
            }

            /// `Stream.iterate(seed, next)`: without an end.
            pub fn iterate(
                seed: $t,
                next: impl FnMut($t) -> Result<$t, super::Throwable> + 'a,
            ) -> $stream<'a, $($param)?> {
                type Has<T> = fn(T) -> Result<bool, super::Throwable>;
                let has = None::<Has<$t>>;
                let source = super::stream_sources::Iterated::new(seed, has, next, $unset);
                $stream(super::pipeline::Pipe::of(source, Default::default()))
            }

            /// `Stream.iterate(seed, has, next)`: while `has` is true.
            pub fn iterate_while(
                seed: $t,
                has: impl FnMut($t) -> Result<bool, super::Throwable> + 'a,
                next: impl FnMut($t) -> Result<$t, super::Throwable> + 'a,
            ) -> $stream<'a, $($param)?> {
                let source = super::stream_sources::Iterated::new(seed, Some(has), next, $unset);
                $stream(super::pipeline::Pipe::of(source, Default::default()))
            }

            /// `Stream.generate(make)`: without an end.
            pub fn generate(
                make: impl FnMut() -> Result<$t, super::Throwable> + 'a,
            ) -> $stream<'a, $($param)?> {
                let source = super::stream_sources::Generated(make);
                $stream(super::pipeline::Pipe::of(source, Default::default()))
            }

            /// `Stream.of(a, b)`: `of([a, b])`. For an array,
            /// `arrays::stream(&array)` and the others there.
            pub fn of(elements: impl IntoIterator<Item = $t>) -> $stream<'a, $($param)?> {
                $stream(super::stream_sources::of_given(elements.into_iter().collect()))
            }

            /// `Stream.empty()`.
            pub fn empty() -> $stream<'a, $($param)?> {
                $stream::of([])
            }
        }

        impl<$($param: Object)?> $stream<'static, $($param)?> {
            /// `s.iterator()`, for a stream whose closures borrow nothing.
            /// The elements are worked out one by one as it is asked.
            pub fn iterator(&self) -> super::Iterator<$t> {
                self.0.iterator()
            }
        }

        /// A stream equals only itself.
        impl<$($param: Object)?> Object for $stream<'static, $($param)?> {
            fn class_name(&self) -> &str {
                concat!("java.util.stream.", stringify!($stream))
            }

            fn equals(&self, other: &Self) -> bool {
                self.same(other)
            }

            fn hash_code(&self) -> i32 {
                super::hash::identity(self.0.identity())
            }

            fn to_jstring(&self) -> super::JString {
                super::identity_text(self.class_name())
            }

            fn same(&self, other: &Self) -> bool {
                // The method of the handle itself.
                self.same(other)
            }
        }

        impl<$($param: Object)?> std::fmt::Debug for $stream<'_, $($param)?> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(stringify!($stream))
            }
        }
    };
}
pub(super) use stream_handle;
