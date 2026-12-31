//! Which objects are one, what a stream asks again after an exception, and
//! collections that hold themselves. Every text is what JDK 25 prints for
//! the same calls.

use std::cell::Cell;
use std::rc::Rc;

use super::super::jvm;
use super::held::stopped;
use super::illegal_state;
use jvm::{
    ArrayList, Collection, Comparator, DoubleStream, Entry, HashMap, HashSet, IntStream, Iterator,
    JString, LinkedHashMap, LinkedHashSet, List, LongStream, Map, Object, Optional, OrThrow, Set,
    Stream, Throwable, V, arrays, attempt, collections, collectors, objects, v,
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

/// Equal to every other with its name, whatever its number is.
#[derive(Clone)]
struct Named(Rc<(&'static str, i32)>);

fn named(name: &'static str, number: i32) -> Named {
    Named(Rc::new((name, number)))
}

impl Object for Named {
    fn class_name(&self) -> &str {
        "Named"
    }

    fn equals(&self, other: &Named) -> bool {
        self.0.0 == other.0.0
    }

    fn hash_code(&self) -> i32 {
        JString::new(self.0.0).hash_code()
    }

    fn to_jstring(&self) -> JString {
        format!("{}{}", self.0.0, self.0.1).into()
    }

    fn same(&self, other: &Named) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn asks(&self) -> bool {
        true
    }
}

/// Two elements that come in an order that changes from run to run, and
/// that a comparator takes for equal.
fn tied<T: Object>(make: impl Fn(i32) -> T + 'static) -> String {
    let made = Set::of([0, 1]).stream().map(move |i| Ok(make(i)));
    let sorted = made.sorted_by(&Comparator::new(|_, _| Ok(0)));
    sorted.to_list().or_throw().to_jstring().to_string()
}

const TIE: &str = "the order of equal elements of a Set or Map without a fixed order";

/// Which of the two comes first shows only when the program can tell them
/// apart.
#[test]
fn equal_elements_that_hold_the_same_objects_have_no_order() {
    let a = named("a", 1);
    let with = |make: fn(&Named, i32) -> V| {
        let a = a.clone();
        move |i| make(&a, i)
    };
    let list = with(|a, _| v(&List::of([v(a), v(&2)])));
    assert_eq!(tied(list), "[[a1, 2], [a1, 2]]");
    let entry = with(|a, _| v(&Map::entry(1, a.clone())));
    assert_eq!(tied(entry), "[1=a1, 1=a1]");
    let optional = with(|a, _| v(&Optional::of(List::of([a.clone()]))));
    assert_eq!(tied(optional), "[Optional[[a1]], Optional[[a1]]]");
    let set = with(|a, _| v(&HashSet::from(&List::of([a.clone()]))));
    assert_eq!(tied(set), "[[a1], [a1]]");
    let map = with(|a, _| {
        v(&LinkedHashMap::from(&Map::of([
            ("k".into(), v(&List::of([a.clone()]))) as (JString, V),
        ])))
    });
    assert_eq!(tied(map), "[{k=[a1]}, {k=[a1]}]");
    let sets = |i| match i {
        0 => LinkedHashSet::from(&List::of([1, 2])),
        _ => HashSet::from(&List::of([2, 1])),
    };
    assert_eq!(tied(sets), "[[1, 2], [1, 2]]");

    let told_apart: [fn(&Named, i32) -> V; 7] = [
        |_, i| v(&named("a", i)),
        |a, i| v(&List::of([v(a), v(&i)])),
        |_, i| v(&List::of([named("a", i)])),
        |_, i| v(&Map::entry(named("a", i), 1)),
        |_, i| v(&Optional::of(named("a", i))),
        |_, i| v(&HashSet::from(&List::of([named("a", i)]))),
        |a, i| match i {
            0 => v(&List::of([a.clone()])),
            _ => v(&Set::of([a.clone()])),
        },
    ];
    for make in told_apart {
        assert_eq!(stopped(|| tied(with(make))).as_deref(), Some(TIE));
    }
}

/// A collection that holds itself is gone through once, also by way of
/// another one.
#[test]
fn elements_that_hold_themselves_can_be_equal_for_a_comparator() {
    let list = |_| {
        let list = ArrayList::new::<V>();
        list.add(v(&list));
        v(&list)
    };
    assert_eq!(tied(list), "[[(this Collection)], [(this Collection)]]");
    let map = |_| {
        let map = HashMap::new::<i32, V>();
        map.put(1, v(&map));
        v(&map)
    };
    assert_eq!(tied(map), "[{1=(this Map)}, {1=(this Map)}]");
    let sizes = Set::of([0, 1]).stream().map(|_: i32| {
        let list = ArrayList::new::<V>();
        list.add(v(&Optional::of(list.clone())));
        list.add(v(&List::of([list.clone()])));
        Ok(Optional::of(list))
    });
    let sizes = sizes.sorted_by(&Comparator::new(|_, _| Ok(0)));
    let sizes = sizes.map(|list| Ok(list.get().or_throw().size())).to_list();
    assert_eq!(sizes.or_throw().to_jstring().to_string(), "[2, 2]");
}
