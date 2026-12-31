//! Which objects are one, what a stream asks again after an exception, and
//! collections that hold themselves. Every text is what JDK 25 prints for
//! the same calls.

use std::cell::Cell;

use super::super::jvm;
use super::held::stopped;
use super::illegal_state;
use jvm::{
    ArrayList, Collection, DoubleStream, Entry, IntStream, Iterator, JString, List, LongStream,
    Map, Object, Optional, OrThrow, Stream, Throwable, V, arrays, attempt, collections, collectors,
    objects,
};

/// The first of the elements, of a new walk.
fn first<T: Object>(of: impl Into<Collection<T>>) -> T {
    of.into().iterator().next().or_throw()
}

/// Each walk over the entries of `Map.of` and `partitioningBy` makes other
/// ones, which the maps do not keep.
#[test]
fn an_entry_that_each_walk_makes_is_another_one() {
    let one: Map<JString, i32> = Map::of([("a".into(), 1)]);
    let two = Map::of([("a".into(), 1), ("b".into(), 2)]);
    let numbers = Stream::of([1, 2, 3]);
    let split = numbers.collect(&collectors::partitioning_by(|i| Ok(i > 1)));
    let split = split.or_throw();
    // One walk, the next one, and the entry with itself.
    fn told<K: Object, V: Object>(entry: impl Fn() -> Entry<K, V>) -> [bool; 3] {
        let (x, y) = (entry(), entry());
        [x.same(&y), x.equals(&y), x.same(&x.clone())]
    }
    let set = one.entry_set();
    let of_two = || {
        let all = two.entry_set().stream();
        let all = all.filter(|e: Entry<JString, i32>| Ok(e.get_value() == 1));
        first(all.collect(&collectors::to_set()).or_throw())
    };
    let entry = Map::entry(1, 2);
    assert_eq!(told(|| first(set.clone())), [true, true, true]);
    assert_eq!(told(|| first(one.entry_set())), [false, true, true]);
    assert_eq!(told(of_two), [false, true, true]);
    assert_eq!(told(|| entry.clone()), [true, true, true]);
    assert_eq!(told(|| first(split.entry_set())), [false, true, true]);
}

/// `s.toList()` of no elements is one object, which `List.of()` is not.
#[test]
fn a_stream_of_nothing_gives_one_list() {
    let none = Stream::of([1, 2]).filter(|x| Ok(x > 2)).to_list();
    let none = none.or_throw();
    let list = IntStream::empty().boxed().to_list().or_throw();
    assert!(none.same(&list) && none.equals(&list));
    let collected = Stream::empty().collect(&collectors::to_unmodifiable_list());
    let of = List::of([]);
    assert!(collected.or_throw().same(&of) && List::copy_of(&none).same(&of));
    let others = [
        of,
        ArrayList::new(),
        collections::empty_list(),
        List::of([1]).sub_list(0, 0).or_throw(),
        none.sub_list(0, 0).or_throw(),
        Stream::of([1]).to_list().or_throw(),
    ];
    assert!(others.iter().all(|other| !none.same(other)));
    let one = || Stream::of([1]).to_list().or_throw();
    assert!(!one().same(&one()));
}

/// What `n` calls of `hasNext` and `next` give, after an exception too.
fn walk<T: Object>(it: &Iterator<T>, n: i32) -> String {
    let mut text = String::new();
    for _ in 0..n {
        let next = jvm::attempt(|| {
            text += &format!("{} ", it.has_next());
            it.next()
        });
        text += &match next {
            Ok(x) => objects::to_string(&x).to_string(),
            Err(e) => e.get_message().map_or("none".into(), |m| m.to_string()),
        };
        text += ", ";
    }
    text
}

/// A function that throws when it is called for the `n`th time.
fn failing<T>(n: i32) -> impl FnMut(T) -> Result<T, Throwable> {
    let left = Cell::new(n);
    move |x| match left.replace(left.get() - 1) {
        1 => Err(illegal_state("x")),
        _ => Ok(x),
    }
}

/// The element of `Stream.of(x)` comes again when an exception did not let
/// it through. The others do not.
#[test]
fn the_one_element_of_a_stream_stays_after_an_exception() {
    let one = "x, true 5, false none, ";
    assert_eq!(walk(&Stream::of([5]).map(failing(1)).iterator(), 3), one);
    assert_eq!(walk(&IntStream::of([5]).map(failing(1)).iterator(), 3), one);
    assert_eq!(
        walk(&LongStream::of([5]).map(failing(1)).iterator(), 3),
        one
    );
    let optional = Optional::of(5).stream();
    assert_eq!(walk(&optional.map(failing(1)).iterator(), 3), one);
    let both = Stream::concat(&Stream::of([5]), &Stream::of([6]));
    let both = walk(&both.map(failing(1)).iterator(), 4);
    assert_eq!(both, "x, true 5, true 6, false none, ");
    let two = walk(&Stream::of([5, 6]).map(failing(1)).iterator(), 3);
    assert_eq!(two, "x, true 6, false none, ");
    let listed = List::of([5]).stream().map(failing(1));
    assert_eq!(walk(&listed.iterator(), 2), "x, false none, ");
    let array = arrays::stream(&vec![5].into()).map(failing(1));
    assert_eq!(walk(&array.iterator(), 2), "x, false none, ");
    assert_eq!(Stream::of([5]).count().or_throw(), 1);
}

/// When the first `hasNext` of `iterate` throws, `next` goes on from what
/// the variable for the element has: 0 or `null`.
#[test]
fn an_iterate_goes_on_after_an_exception() {
    let ints = |n| {
        let mut fail = failing(n);
        IntStream::iterate_while(7, move |x| Ok(fail(x)? < 9), |x| Ok(x + 1)).iterator()
    };
    assert_eq!(walk(&ints(1), 3), "x, true 1, true 2, ");
    assert_eq!(walk(&ints(2), 3), "true 7, x, true 8, ");
    assert_eq!(walk(&ints(3), 4), "true 7, true 8, x, false none, ");
    let mut fail = failing(1);
    let has = move |x| Ok(fail(x)? < 9);
    let longs = LongStream::iterate_while(7, has, |x| Ok(x + 1));
    assert_eq!(walk(&longs.iterator(), 3), "x, true 1, true 2, ");
    let mut fail = failing(1);
    let has = move |x| Ok(fail(x)? < 9.0);
    let doubles = DoubleStream::iterate_while(7.0, has, |x| Ok(x + 1.0));
    assert_eq!(walk(&doubles.iterator(), 3), "x, true 1.0, true 2.0, ");
    let mut fail = failing(1);
    let has = move |x: Option<i32>| Ok(fail(x)?.unwrap_or(0) < 9);
    let next = |x: Option<i32>| Ok(x.map_or(Some(8), |x| (x < 8).then_some(x + 1)));
    let objects = Stream::iterate_while(Some(7), has, next);
    assert_eq!(
        walk(&objects.iterator(), 4),
        "x, true 8, true null, true 8, "
    );
    let failing_next = IntStream::iterate(7, failing(1));
    assert_eq!(walk(&failing_next.iterator(), 3), "true 7, x, true 7, ");

    // The null that `next` would have is no `i32`.
    let mut fail = failing(1);
    let has = move |x| Ok(fail(x)? < 9);
    let numbers = Stream::iterate_while(7, has, |x| Ok(x + 1)).iterator();
    assert!(jvm::attempt(|| Ok(numbers.has_next())).is_err());
    let why = "a Stream.iterate that goes on after its first hasNext threw";
    assert_eq!(stopped(|| numbers.has_next()).as_deref(), Some(why));
}
