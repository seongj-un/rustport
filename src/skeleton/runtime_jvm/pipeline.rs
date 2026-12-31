//! How a stream works. It is a chain of stages: the head, which has a
//! source, and an operation after the other. Nothing runs until the last
//! operation asks for the elements. Then each stage makes a sink that hands
//! on to the sink of the next one, and the source pushes its elements into
//! the first of them, one by one.
//!
//! A pipeline is short when something in it may have enough before the
//! source is at its end. Only then the source is asked for one element at a
//! time, and the sinks whether they are done.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use super::collection::Action;
use super::exceptions::{illegal_state_message, out_of_memory};
use super::{OrThrow, Throwable};

pub(super) type Step = Result<(), Throwable>;
/// Whether the elements of a pipeline come in an order that changes from run
/// to run.
pub(super) type Varied = Rc<Cell<bool>>;

/// Where the elements come from. The first of these calls looks at how many
/// there are, and later ones find out when the collection was changed since.
pub(super) trait Source<T> {
    /// How many elements there are, when that is known.
    fn size(&mut self) -> Option<i64>;

    /// Gives all elements.
    fn all(&mut self, to: &mut Action<'_, T>) -> Step;

    /// Gives one element, or says that there is none.
    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable>;

    /// Says that the order does not matter. A source whose order changes from
    /// run to run stops the program without this, and sets `varied` with it.
    fn in_any_order(&mut self, _varied: &Varied) {}
}

thread_local! {
    /// How many [`NoOrder`] there are.
    static NO_ORDER: Cell<u32> = const { Cell::new(0) };
}

/// Is there while a source gives elements in an order that changes from run
/// to run.
pub(super) struct NoOrder(());

impl NoOrder {
    pub(super) fn start(varies: bool) -> Option<NoOrder> {
        varies.then(|| {
            NO_ORDER.set(NO_ORDER.get() + 1);
            NoOrder(())
        })
    }

    pub(super) fn is_at_work() -> bool {
        NO_ORDER.get() > 0
    }
}

impl Drop for NoOrder {
    fn drop(&mut self) {
        NO_ORDER.set(NO_ORDER.get() - 1);
    }
}

/// What takes the elements.
pub(super) trait Sink<T> {
    /// Before the first element, with how many there will be, when that is
    /// known.
    fn begin(&mut self, size: Option<i64>) -> Step;

    /// Says that the JDK does not count on the number that `begin` gives.
    fn uncounted(&mut self) {}

    fn accept(&mut self, x: T) -> Step;

    fn end(&mut self) -> Step;

    /// Whether it needs no more elements.
    fn done(&mut self) -> bool;
}

/// What is known of the elements of a stage.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Facts {
    /// They are in natural order.
    pub(super) natural: bool,
    /// None equals another.
    pub(super) distinct: bool,
    /// A stage up to this one may have enough before the end.
    pub(super) short: bool,
}

/// How a pipeline runs.
#[derive(Clone, Default)]
pub(super) struct How {
    pub(super) short: bool,
    /// Nothing after this stage depends on the order.
    pub(super) any_order: bool,
    pub(super) varied: Varied,
}

impl How {
    pub(super) fn in_any_order() -> How {
        How {
            any_order: true,
            ..How::default()
        }
    }

    fn of(&self, short: bool) -> How {
        How {
            short,
            ..self.clone()
        }
    }
}

/// A source and the sinks after it.
pub(super) trait Running {
    /// Pushes all elements through, from `begin` to `end`.
    fn run(&mut self, short: bool) -> Step;

    fn begin(&mut self) -> Step;

    fn one(&mut self) -> Result<bool, Throwable>;

    fn end(&mut self) -> Step;

    fn done(&mut self) -> bool;
}

struct Flow<'s, T> {
    source: Box<dyn Source<T> + 's>,
    sink: Box<dyn Sink<T> + 's>,
    /// Whether the order of the source changes from run to run.
    varies: bool,
}

impl<T> Running for Flow<'_, T> {
    fn run(&mut self, short: bool) -> Step {
        self.begin()?;
        if short {
            while !self.sink.done() && self.one()? {}
        } else {
            let _no_order = NoOrder::start(self.varies);
            let Flow { source, sink, .. } = self;
            source.all(&mut |x| sink.accept(x))?;
        }
        self.end()
    }

    fn begin(&mut self) -> Step {
        self.sink.begin(self.source.size())
    }

    fn one(&mut self) -> Result<bool, Throwable> {
        let _no_order = NoOrder::start(self.varies);
        let Flow { source, sink, .. } = self;
        source.one(&mut |x| sink.accept(x))
    }

    fn end(&mut self) -> Step {
        self.sink.end()
    }

    fn done(&mut self) -> bool {
        self.sink.done()
    }
}

/// A stage of a stream, whose elements are `T`. It is used once.
pub(super) trait Stage<T> {
    fn facts(&self) -> Facts;

    /// How many elements come out of it, when that is known. In any case it
    /// looks at the source, as [`Source::size`] does.
    fn size(&self) -> Result<Option<i64>, Throwable>;

    /// Makes the sinks of this stage and those before it.
    fn start<'s>(
        &self,
        sink: Box<dyn Sink<T> + 's>,
        how: How,
    ) -> Result<Box<dyn Running + 's>, Throwable>
    where
        Self: 's;

    /// The source of a stage that is only that.
    fn source<'s>(&self) -> Result<Option<Box<dyn Source<T> + 's>>, Throwable>
    where
        Self: 's,
    {
        Ok(None)
    }

    /// Forgets the source, if it is one.
    fn close(&self) {}

    /// What the source does when a stream over it is closed.
    fn on_close(&self) {}

    /// Gives up the stage before it, which is dropped after this one.
    fn before<'s>(&mut self) -> Option<Box<dyn Held<'s> + 's>>
    where
        Self: 's,
    {
        None
    }
}

/// A stage that another one held, whatever its elements are.
pub(super) trait Held<'a> {
    /// The one before it, when no stream needs it any more.
    fn before(&mut self) -> Option<Box<dyn Held<'a> + 'a>>;
}

impl<'a, T: 'static> Held<'a> for Rc<dyn Stage<T> + 'a> {
    fn before(&mut self) -> Option<Box<dyn Held<'a> + 'a>> {
        Rc::get_mut(self)?.before()
    }
}

struct Head<'a, T> {
    source: RefCell<Option<Box<dyn Source<T> + 'a>>>,
    facts: Facts,
    on_close: Option<Box<dyn Fn() + 'a>>,
}

impl<'a, T> Head<'a, T> {
    fn take(&self) -> Result<Box<dyn Source<T> + 'a>, Throwable> {
        self.source.take().ok_or_else(no_source)
    }
}

fn no_source() -> Throwable {
    illegal_state_message("source already consumed or closed")
}

impl<T> Stage<T> for Head<'_, T> {
    fn facts(&self) -> Facts {
        self.facts
    }

    fn size(&self) -> Result<Option<i64>, Throwable> {
        // It is not there while it is asked: a comparator of the program can
        // close the stream meanwhile, and the last operation goes on.
        let mut source = self.take()?;
        let size = source.size();
        self.source.replace(Some(source));
        Ok(size)
    }

    fn start<'s>(
        &self,
        sink: Box<dyn Sink<T> + 's>,
        how: How,
    ) -> Result<Box<dyn Running + 's>, Throwable>
    where
        Self: 's,
    {
        let mut source = self.take()?;
        let before = how.varied.replace(false);
        if how.any_order {
            source.in_any_order(&how.varied);
        }
        let varies = how.varied.get();
        how.varied.set(before || varies);
        Ok(Box::new(Flow {
            source,
            sink,
            varies,
        }))
    }

    fn source<'s>(&self) -> Result<Option<Box<dyn Source<T> + 's>>, Throwable>
    where
        Self: 's,
    {
        Ok(Some(self.take()?))
    }

    fn close(&self) {
        self.source.take();
    }

    fn on_close(&self) {
        if let Some(on_close) = &self.on_close {
            on_close();
        }
    }
}

/// What an operation makes its sink of: `A` comes in and `B` goes out. The
/// stages after it run as `how` says, and those before it set `varied`.
pub(super) trait Link<A, B> {
    fn link<'s>(
        self,
        next: Box<dyn Sink<B> + 's>,
        size: Size,
        how: &How,
        varied: &Varied,
    ) -> Box<dyn Sink<A> + 's>
    where
        Self: 's;
}

/// How many elements an operation lets through.
#[derive(Debug, Clone, Copy)]
pub(super) enum Size {
    Same,
    Unknown,
    Slice { skip: i64, limit: Option<i64> },
}

impl Size {
    pub(super) fn after(self, size: Option<i64>) -> Option<i64> {
        match self {
            Size::Same => size,
            Size::Unknown => None,
            Size::Slice { skip, limit } => {
                let left = size.map(|n| (n - skip).max(0));
                left.map(|n| limit.map_or(n, |limit| n.min(limit)))
            }
        }
    }
}

/// Whether the result of an operation depends on the order of what comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    /// Only when what comes after depends on it.
    Kept,
    Matters,
    /// It makes an order of its own.
    New,
}

/// What an operation does with what is known of the stage before it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rules {
    pub(super) facts: Facts,
    pub(super) size: Size,
    pub(super) order: Order,
}

struct Operation<'a, A: 'static, L> {
    /// `None` only when it is dropped.
    before: Option<Rc<dyn Stage<A> + 'a>>,
    link: Cell<Option<L>>,
    rules: Rules,
}

impl<'a, A, L> Operation<'a, A, L> {
    fn stage(&self) -> &(dyn Stage<A> + 'a) {
        self.before.as_deref().expect("a stage before an operation")
    }

    fn give_up<'s>(&mut self) -> Option<Box<dyn Held<'s> + 's>>
    where
        Self: 's,
        'a: 's,
    {
        let before: Rc<dyn Stage<A> + 's> = self.before.take()?;
        Some(Box::new(before))
    }
}

/// One stage after the other. A call for each inside that of the next would
/// need more stack than there is for a stream that a loop made.
impl<A, L> Drop for Operation<'_, A, L> {
    fn drop(&mut self) {
        let mut held = self.give_up();
        while let Some(mut stage) = held {
            held = stage.before();
        }
    }
}

impl<A, B, L: Link<A, B>> Stage<B> for Operation<'_, A, L> {
    fn facts(&self) -> Facts {
        self.rules.facts
    }

    fn size(&self) -> Result<Option<i64>, Throwable> {
        let size = self.stage().size()?;
        Ok(self.rules.size.after(size))
    }

    fn start<'s>(
        &self,
        sink: Box<dyn Sink<B> + 's>,
        mut how: How,
    ) -> Result<Box<dyn Running + 's>, Throwable>
    where
        Self: 's,
    {
        let link = self.link.take().ok_or_else(no_source)?;
        let varied = match self.rules.order {
            Order::New => Varied::default(),
            _ => how.varied.clone(),
        };
        let sink = link.link(sink, self.rules.size, &how, &varied);
        how.varied = varied;
        how.any_order = match self.rules.order {
            Order::Kept => how.any_order,
            Order::Matters => false,
            Order::New => true,
        };
        self.stage().start(sink, how)
    }

    fn on_close(&self) {
        self.stage().on_close();
    }

    fn before<'s>(&mut self) -> Option<Box<dyn Held<'s> + 's>>
    where
        Self: 's,
    {
        self.give_up()
    }
}

/// A stream of any type of element: what `Stream`, `IntStream` and the
/// others are. Copies are the same stream.
pub(super) struct Pipe<'a, T> {
    stage: Rc<dyn Stage<T> + 'a>,
    used: Rc<Cell<bool>>,
}

/// A stream that `flatMap` was given: it is closed once it is used, also
/// after an exception.
pub(super) struct Closing<'a, T: 'static>(pub(super) Pipe<'a, T>);

impl<T: 'static> Drop for Closing<'_, T> {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl<T> Clone for Pipe<'_, T> {
    fn clone(&self) -> Self {
        Pipe {
            stage: self.stage.clone(),
            used: self.used.clone(),
        }
    }
}

impl<'a, T: 'static> Pipe<'a, T> {
    fn over(stage: impl Stage<T> + 'a) -> Pipe<'a, T> {
        Pipe {
            stage: Rc::new(stage),
            used: Rc::default(),
        }
    }

    pub(super) fn of(source: impl Source<T> + 'a, facts: Facts) -> Pipe<'a, T> {
        Pipe::of_box(Box::new(source), facts)
    }

    pub(super) fn of_box(source: Box<dyn Source<T> + 'a>, facts: Facts) -> Pipe<'a, T> {
        Pipe::over(Head {
            source: RefCell::new(Some(source)),
            facts,
            on_close: None,
        })
    }

    /// One that calls `on_close` when it is closed, also while it runs.
    pub(super) fn closing(source: impl Source<T> + 'a, on_close: impl Fn() + 'a) -> Pipe<'a, T> {
        Pipe::over(Head {
            source: RefCell::new(Some(Box::new(source))),
            facts: Facts::default(),
            on_close: Some(Box::new(on_close)),
        })
    }

    pub(super) fn same(&self, other: &Pipe<'_, T>) -> bool {
        Rc::ptr_eq(&self.used, &other.used)
    }

    /// What `hashCode` tells apart.
    pub(super) fn identity(&self) -> &Rc<Cell<bool>> {
        &self.used
    }

    pub(super) fn facts(&self) -> Facts {
        self.stage.facts()
    }

    /// Uses the stream: `IllegalStateException` for the second time.
    fn take(&self) -> Result<Rc<dyn Stage<T> + 'a>, Throwable> {
        if self.used.replace(true) {
            let message = "stream has already been operated upon or closed";
            return Err(illegal_state_message(message));
        }
        Ok(self.stage.clone())
    }

    /// The stream after another operation.
    pub(super) fn then<B: 'static>(&self, rules: Rules, link: impl Link<T, B> + 'a) -> Pipe<'a, B> {
        let before = self.take().or_throw();
        let short = before.facts().short || rules.facts.short;
        Pipe::over(Operation {
            before: Some(before),
            link: Cell::new(Some(link)),
            rules: Rules {
                facts: Facts {
                    short,
                    ..rules.facts
                },
                ..rules
            },
        })
    }

    pub(super) fn close(&self) {
        self.used.set(true);
        self.stage.close();
        self.stage.on_close();
    }

    // --------------------------------------------- the last operation

    /// Gives the elements to `sink`.
    pub(super) fn end_in(&self, how: &How, sink: impl Sink<T>) -> Step {
        let stage = self.take()?;
        run(&*stage, how, sink)
    }

    /// Gives every element to `action`.
    pub(super) fn each(&self, how: &How, action: impl FnMut(T) -> Step) -> Step {
        self.end_in(how, Each(action))
    }

    /// Gives the elements to `enough` until that is true.
    pub(super) fn until(
        &self,
        how: &How,
        enough: impl FnMut(T) -> Result<bool, Throwable>,
    ) -> Step {
        let done = false;
        self.end_in(&how.of(true), Until { enough, done })
    }

    /// `count()`: without looking at the elements when their number is
    /// known.
    pub(super) fn count(&self) -> Result<i64, Throwable> {
        let stage = self.take()?;
        if let Some(size) = stage.size()? {
            return Ok(size);
        }
        let mut n = 0;
        let count = |_| {
            n += 1;
            Ok(())
        };
        run(&*stage, &How::in_any_order(), Each(count))?;
        Ok(n)
    }

    /// The elements, for an array.
    pub(super) fn to_vec(&self) -> Result<Vec<T>, Throwable> {
        self.to_vec_within(LONGEST)
    }

    /// The same where an array is shorter than `longest`.
    pub(super) fn to_vec_within(&self, longest: i64) -> Result<Vec<T>, Throwable> {
        let stage = self.take()?;
        let size = stage.size()?;
        let mut kept = Vec::new();
        let array = InArray {
            kept: &mut kept,
            size,
            longest,
        };
        run(&*stage, &How::default(), array)?;
        Ok(kept)
    }

    /// The elements one by one, as `spliterator()` gives them.
    fn pulled(&self) -> Result<Box<dyn Source<T> + 'a>, Throwable> {
        let stage = self.take()?;
        if let Some(source) = stage.source()? {
            return Ok(source);
        }
        Ok(Box::new(Pull {
            stage,
            running: None,
            how: How::default(),
            finished: false,
        }))
    }

    /// `concat(a, b)`.
    pub(super) fn concat(&self, other: &Pipe<'a, T>) -> Pipe<'a, T> {
        let (mut a, mut b) = (self.pulled().or_throw(), other.pulled().or_throw());
        // The collections behind them are looked at now.
        let (_, too_many) = size_of_both(a.size(), b.size());
        let source = Two {
            a: Some(a),
            b,
            too_many,
        };
        let both = [self.clone(), other.clone()];
        Pipe::closing(source, move || both.iter().for_each(Pipe::close))
    }
}

impl<T: 'static> Pipe<'static, T> {
    /// `iterator()`.
    pub(super) fn iterator(&self) -> super::Iterator<T> {
        super::Iterator::new(OneByOne {
            source: RefCell::new(self.pulled().or_throw()),
            next: Cell::new(None),
        })
    }
}

fn run<'s, T: 's>(stage: &(dyn Stage<T> + 's), how: &How, sink: impl Sink<T> + 's) -> Step {
    let short = how.short || stage.facts().short;
    stage.start(Box::new(sink), how.of(short))?.run(short)
}

struct Each<F>(F);

impl<T, F: FnMut(T) -> Step> Sink<T> for Each<F> {
    fn begin(&mut self, _size: Option<i64>) -> Step {
        Ok(())
    }

    fn accept(&mut self, x: T) -> Step {
        (self.0)(x)
    }

    fn end(&mut self) -> Step {
        Ok(())
    }

    fn done(&mut self) -> bool {
        false
    }
}

struct Until<F> {
    enough: F,
    done: bool,
}

impl<T, F: FnMut(T) -> Result<bool, Throwable>> Sink<T> for Until<F> {
    fn begin(&mut self, _size: Option<i64>) -> Step {
        Ok(())
    }

    fn accept(&mut self, x: T) -> Step {
        if !self.done {
            self.done = (self.enough)(x)?;
        }
        Ok(())
    }

    fn end(&mut self) -> Step {
        Ok(())
    }

    fn done(&mut self) -> bool {
        self.done
    }
}

/// How many elements are too many for the array of a stream.
pub(super) const LONGEST: i64 = i32::MAX as i64 - 8;

/// `OutOfMemoryError` for as many elements as no array has. The JDK gives up
/// there too, for less when the JVM has less memory.
pub(super) fn check_length(n: i64, longest: i64) -> Step {
    match n < longest {
        true => Ok(()),
        false => Err(out_of_memory("Java heap space")),
    }
}

/// An array for as many elements as there will be. One with a known size
/// takes no other number of them.
struct InArray<'s, T> {
    kept: &'s mut Vec<T>,
    size: Option<i64>,
    longest: i64,
}

impl<T> Sink<T> for InArray<'_, T> {
    fn begin(&mut self, size: Option<i64>) -> Step {
        check_length(self.size.unwrap_or(0), self.longest)?;
        match self.size {
            Some(fixed) if size != Some(fixed) => {
                let size = size.unwrap_or(-1);
                let message = format!("Begin size {size} is not equal to fixed size {fixed}");
                Err(illegal_state_message(&message))
            }
            _ => Ok(()),
        }
    }

    fn accept(&mut self, x: T) -> Step {
        match self.size {
            Some(size) if self.kept.len() as i64 >= size => {
                let message = format!("Accept exceeded fixed size of {size}");
                Err(illegal_state_message(&message))
            }
            _ => {
                self.kept.push(x);
                check_length(self.kept.len() as i64, self.longest)
            }
        }
    }

    fn end(&mut self) -> Step {
        let n = self.kept.len() as i64;
        match self.size {
            Some(size) if n < size => {
                let message = format!("End size {n} is less than fixed size {size}");
                Err(illegal_state_message(&message))
            }
            _ => Ok(()),
        }
    }

    fn done(&mut self) -> bool {
        false
    }
}

// ----------------------------------------------------------- one by one

type Buffer<T> = Rc<RefCell<VecDeque<T>>>;

/// A stream as a source: one element of its source goes through all of its
/// stages, and what comes out of them waits here.
struct Pull<'a, T> {
    stage: Rc<dyn Stage<T> + 'a>,
    running: Option<(Box<dyn Running + 'a>, Buffer<T>)>,
    how: How,
    finished: bool,
}

struct Waiting<T>(Buffer<T>);

impl<T> Sink<T> for Waiting<T> {
    fn begin(&mut self, _size: Option<i64>) -> Step {
        Ok(())
    }

    fn accept(&mut self, x: T) -> Step {
        self.0.borrow_mut().push_back(x);
        Ok(())
    }

    fn end(&mut self) -> Step {
        Ok(())
    }

    fn done(&mut self) -> bool {
        false
    }
}

impl<T: 'static> Pull<'_, T> {
    fn next(&mut self) -> Result<Option<T>, Throwable> {
        if self.running.is_none() {
            if self.finished {
                return Ok(None);
            }
            let buffer = Buffer::default();
            let how = self.how.of(self.stage.facts().short);
            let mut running = self.stage.start(Box::new(Waiting(buffer.clone())), how)?;
            running.begin()?;
            self.running = Some((running, buffer));
        }
        let Some((running, buffer)) = &mut self.running else {
            return Ok(None);
        };
        loop {
            let next = buffer.borrow_mut().pop_front();
            if next.is_some() {
                return Ok(next);
            }
            let mut lost = Lost(Some(buffer));
            if running.done() || !running.one()? {
                if !self.finished {
                    running.end()?;
                    self.finished = true;
                    lost.0 = None;
                    continue;
                }
                return Ok(None);
            }
            lost.0 = None;
        }
    }
}

impl<T: 'static> Source<T> for Pull<'_, T> {
    fn size(&mut self) -> Option<i64> {
        self.stage.size().or_throw()
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        if self.running.is_none() && !self.finished {
            self.finished = true;
            return run(&*self.stage, &self.how, Each(to));
        }
        while self.one(to)? {}
        Ok(())
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        match self.next()? {
            Some(x) => to(x).map(|()| true),
            None => Ok(false),
        }
    }

    fn in_any_order(&mut self, varied: &Varied) {
        self.how.any_order = true;
        self.how.varied = varied.clone();
    }
}

/// Takes the first element out when it is dropped with a buffer: an exception
/// leaves out the first of what came with it, and what is asked next goes on
/// behind that.
struct Lost<'b, T>(Option<&'b RefCell<VecDeque<T>>>);

impl<T> Drop for Lost<'_, T> {
    fn drop(&mut self) {
        if let Some(Ok(mut buffer)) = self.0.map(RefCell::try_borrow_mut) {
            buffer.pop_front();
        }
    }
}

/// One source after another.
struct Two<'a, T> {
    /// `None` once it is at its end.
    a: Option<Box<dyn Source<T> + 'a>>,
    b: Box<dyn Source<T> + 'a>,
    /// There were too many of them to count when it was made.
    too_many: bool,
}

fn size_of_both(a: Option<i64>, b: Option<i64>) -> (Option<i64>, bool) {
    match (a, b) {
        (Some(a), Some(b)) => (a.checked_add(b), a.checked_add(b).is_none()),
        _ => (None, false),
    }
}

impl<T> Source<T> for Two<'_, T> {
    fn size(&mut self) -> Option<i64> {
        let b = self.b.size();
        match &mut self.a {
            _ if self.too_many => None,
            Some(a) => size_of_both(a.size(), b).0,
            None => b,
        }
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        if let Some(mut a) = self.a.take() {
            a.all(to)?;
        }
        self.b.all(to)
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        if let Some(a) = &mut self.a {
            if a.one(to)? {
                return Ok(true);
            }
            self.a = None;
        }
        self.b.one(to)
    }

    fn in_any_order(&mut self, varied: &Varied) {
        for source in self.a.iter_mut().chain([&mut self.b]) {
            source.in_any_order(varied);
        }
    }
}

/// The iterator of a stream.
struct OneByOne<T> {
    source: RefCell<Box<dyn Source<T>>>,
    next: Cell<Option<T>>,
}

impl<T> super::Iterate<T> for OneByOne<T> {
    fn has_next(&self) -> bool {
        let next = self.next.take();
        if next.is_some() {
            self.next.set(next);
            return true;
        }
        let Ok(mut source) = self.source.try_borrow_mut() else {
            super::unsupported("an iterator that the stream it is of asks");
        };
        let keep = &mut |x| {
            self.next.set(Some(x));
            Ok(())
        };
        source.one(keep).or_throw()
    }

    fn next(&self) -> Result<T, Throwable> {
        self.has_next();
        self.next
            .take()
            .ok_or_else(super::exceptions::no_such_element)
    }
}
