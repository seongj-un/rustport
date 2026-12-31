//! Which objects are one, what a stream asks again after an exception, and
//! collections that hold themselves. Every text is what JDK 25 prints for
//! the same calls.

use super::super::jvm;
use jvm::{
    ArrayList, Collection, Entry, IntStream, Iterator, JString, List, Map, Object, OrThrow, Stream,
    V, attempt, collections, collectors, objects,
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
