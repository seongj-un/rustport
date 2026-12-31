//! `java.util.stream.Collector`. What there is of them is in
//! [`collectors`](super::collectors).

use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

use super::pipeline::{How, Sink, Step, Varied};
use super::{JString, Object, Stream, Throwable, identity_text, unsupported};

/// A `Collector<T, ?, R>`: how `collect` makes an `R` of the elements of a
/// stream. It is used as often as one likes, and its closures may borrow
/// what is around them for as long as `'a`, as those of a [`Stream`].
pub struct Collector<'a, T, R>(Rc<dyn Collects<T, R> + 'a>);

impl<T, R> Clone for Collector<'_, T, R> {
    fn clone(&self) -> Self {
        Collector(self.0.clone())
    }
}

trait Collects<T, R> {
    fn start<'s>(&self, varied: &Varied) -> Result<Box<dyn Filling<T, R> + 's>, Throwable>
    where
        Self: 's;
}

/// A result on its way.
pub(super) trait Filling<T, R> {
    fn add(&mut self, x: T) -> Step;

    fn finish(self: Box<Self>) -> Result<R, Throwable>;
}

/// How a collector works: `make` gives something to add the elements to,
/// and `finish` makes the result of it.
struct Way<M, A, F> {
    make: M,
    add: A,
    finish: F,
}

struct Made<S, M, A, F>(Rc<Way<M, A, F>>, PhantomData<fn() -> S>);

struct SoFar<S, M, A, F> {
    way: Rc<Way<M, A, F>>,
    so_far: S,
}

impl<T, R, S, M, A, F> Collects<T, R> for Made<S, M, A, F>
where
    M: Fn(&Varied) -> Result<S, Throwable>,
    A: Fn(&mut S, T) -> Step,
    F: Fn(S) -> Result<R, Throwable>,
{
    fn start<'s>(&self, varied: &Varied) -> Result<Box<dyn Filling<T, R> + 's>, Throwable>
    where
        Self: 's,
    {
        let so_far = (self.0.make)(varied)?;
        let way = self.0.clone();
        Ok(Box::new(SoFar { way, so_far }))
    }
}

impl<T, R, S, M, A, F> Filling<T, R> for SoFar<S, M, A, F>
where
    A: Fn(&mut S, T) -> Step,
    F: Fn(S) -> Result<R, Throwable>,
{
    fn add(&mut self, x: T) -> Step {
        (self.way.add)(&mut self.so_far, x)
    }

    fn finish(self: Box<Self>) -> Result<R, Throwable> {
        (self.way.finish)(self.so_far)
    }
}

impl<'a, T, R> Collector<'a, T, R> {
    /// A collector for which the order of the elements makes no difference,
    /// or that looks at the [`Varied`] it gets: once that is set, they come
    /// in an order that changes from run to run.
    pub(super) fn new<S: 'a>(
        make: impl Fn(&Varied) -> Result<S, Throwable> + 'a,
        add: impl Fn(&mut S, T) -> Step + 'a,
        finish: impl Fn(S) -> Result<R, Throwable> + 'a,
    ) -> Collector<'a, T, R> {
        let way = Way { make, add, finish };
        Collector(Rc::new(Made(Rc::new(way), PhantomData)))
    }

    /// A collector whose result shows the order of the elements, when there
    /// are two.
    pub(super) fn in_order<S: 'a>(
        make: impl Fn() -> Result<S, Throwable> + 'a,
        add: impl Fn(&mut S, T) -> Step + 'a,
        finish: impl Fn(S) -> Result<R, Throwable> + 'a,
    ) -> Collector<'a, T, R> {
        Collector::new(
            move |varied| Ok((make()?, varied.clone(), false)),
            move |(so_far, varied, has_one), x| {
                if std::mem::replace(has_one, true) && varied.get() {
                    stop_for_order();
                }
                add(so_far, x)
            },
            move |(so_far, ..)| finish(so_far),
        )
    }

    pub(super) fn start(&self, varied: &Varied) -> Result<Box<dyn Filling<T, R> + 'a>, Throwable>
    where
        T: 'a,
        R: 'a,
    {
        self.0.start(varied)
    }

    /// `c == other`: the same collector.
    pub fn same(&self, other: &Collector<'_, T, R>) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }
}

/// Stops the program where a result would show the order of elements that
/// come in another one each time it runs.
pub(super) fn stop_for_order() -> ! {
    unsupported("the order of the elements of a collect, which changes from run to run,")
}

/// The JDK's is a record of functions: two equal each other when their
/// functions are the same objects, as those of two `toList()` and not those
/// of two `counting()`.
impl<T: 'static, R: 'static> Object for Collector<'static, T, R> {
    fn class_name(&self) -> &str {
        "java.util.stream.Collectors$CollectorImpl"
    }

    fn equals(&self, other: &Self) -> bool {
        self.same(other) || unsupported("the equals of a Collector")
    }

    fn hash_code(&self) -> i32 {
        unsupported("the hashCode of a Collector")
    }

    fn to_jstring(&self) -> JString {
        identity_text(self.class_name())
    }

    fn same(&self, other: &Self) -> bool {
        // The method of the handle itself.
        self.same(other)
    }
}

impl<T, R> fmt::Debug for Collector<'_, T, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Collector")
    }
}

/// The last operation of a stream that is collected.
struct Collecting<'c, 's, T: 'c, R: 'c> {
    by: &'s Collector<'c, T, R>,
    varied: Varied,
    so_far: &'s mut Option<Box<dyn Filling<T, R> + 'c>>,
}

impl<T, R> Sink<T> for Collecting<'_, '_, T, R> {
    fn begin(&mut self, _size: Option<i64>) -> Step {
        *self.so_far = Some(self.by.start(&self.varied)?);
        Ok(())
    }

    fn accept(&mut self, x: T) -> Step {
        match self.so_far {
            Some(so_far) => so_far.add(x),
            None => Ok(()),
        }
    }

    fn end(&mut self) -> Step {
        Ok(())
    }

    fn done(&mut self) -> bool {
        false
    }
}

impl<T: Object> Stream<'_, T> {
    /// `s.collect(by)`: `s.collect(&collectors::to_set())?`.
    pub fn collect<'c, R: 'c>(&self, by: &Collector<'c, T, R>) -> Result<R, Throwable> {
        let how = How::in_any_order();
        let mut so_far = None;
        let to = Collecting {
            by,
            varied: how.varied.clone(),
            so_far: &mut so_far,
        };
        self.0.end_in(&how, to)?;
        match so_far {
            Some(so_far) => so_far.finish(),
            None => Err(super::exceptions::illegal_state()),
        }
    }
}
