//! Which objects are one, what a stream asks again after an exception, and
//! collections that hold themselves. Every text is what JDK 25 prints for
//! the same calls.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::super::jvm;
use super::held::stopped;
use super::illegal_state;
use jvm::{
    Array, ArrayDeque, ArrayList, Collection, Comparator, DoubleStream, Entry, HashMap, HashSet,
    IntStream, Iterator, JString, LinkedHashMap, LinkedHashSet, LinkedList, List, LongStream, Map,
    Object, Optional, OrThrow, Set, Stack, Stream, StringBuilder, Throwable, TreeMap, TreeSet, V,
    arrays, attempt, collections, collectors, objects, v,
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

/// Holds itself, and then `others`.
fn own<C: Object>(c: C, add: impl Fn(&C, V) -> bool, others: &[V]) -> String {
    add(&c, v(&c));
    others.iter().for_each(|x| _ = add(&c, x.clone()));
    c.to_jstring().to_string()
}

/// The text of a collection has a place of its own for the collection
/// itself: `toString` of `AbstractCollection` and `AbstractMap`.
#[test]
fn a_collection_that_holds_itself_has_a_text() {
    let x = [v(&JString::new("x"))];
    let texts = [
        own(ArrayList::new(), |c, x| c.add(x), &x),
        own(LinkedList::new(), |c, x| c.add(x), &x),
        own(Stack::new(), |c, x| c.add(x), &x),
        own(ArrayDeque::new(), |c, x| c.add(x), &x),
        own(LinkedHashSet::new(), |c, x| c.add(x), &x),
    ];
    assert_eq!(texts, ["[(this Collection), x]"; 5]);

    let is = |x: &dyn Fn() -> JString, want: &str| assert_eq!(x().to_string(), want);
    let list = ArrayList::new::<V>();
    list.add(v(&list));
    list.add(v(&1));
    let part = ArrayList::from(&List::of([v(&1)]));
    let part = part.sub_list(0, 1).or_throw();
    part.set(0, v(&part)).or_throw();
    let array = arrays::as_list(&Array::from(vec![V::Null, V::Null]));
    array.set(0, v(&array)).or_throw();
    is(&|| list.to_jstring(), "[(this Collection), 1]");
    is(&|| part.to_jstring(), "[(this Collection)]");
    is(&|| array.to_jstring(), "[(this Collection), null]");
    is(
        &|| List::of([v(&list), v(&2)]).to_jstring(),
        "[[(this Collection), 1], 2]",
    );
    is(
        &|| list.reversed().to_jstring(),
        "[1, [(this Collection), 1]]",
    );
    is(
        &|| collections::singleton_list(list.clone()).to_jstring(),
        "[[(this Collection), 1]]",
    );
    let views: [Collection<V>; 3] = [
        collections::unmodifiable_list(&list).into(),
        collections::unmodifiable_collection(&list),
        collections::unmodifiable_collection(&collections::unmodifiable_list(&list)),
    ];
    for view in views {
        is(&|| view.to_jstring(), "[(this Collection), 1]");
    }
    let set = HashSet::new::<V>();
    set.add(v(&set));
    is(&|| set.to_jstring(), "[(this Collection)]");
    is(
        &|| collections::unmodifiable_set(&set).to_jstring(),
        "[(this Collection)]",
    );
    let lists = ArrayList::new::<Option<List<V>>>();
    lists.add(None);
    lists.add(Some(list.clone()));
    is(&|| lists.to_jstring(), "[null, [(this Collection), 1]]");
    let text = StringBuilder::from_text("").append(&list).to_jstring();
    assert_eq!(text.to_string(), "[(this Collection), 1]");
    let array = Array::from(vec![v(&list)]);
    is(&|| arrays::to_string(&array), "[[(this Collection), 1]]");
    let deep = (0..200).fold(ArrayList::new(), |deep, _| {
        ArrayList::from(&List::of([v(&deep)]))
    });
    assert_eq!(deep.to_jstring().length(), 402);
}

#[test]
fn a_map_that_holds_itself_has_a_text() {
    let is = |x: JString, want: &str| assert_eq!(x.to_string(), want);
    let tree: Map<JString, V> = TreeMap::new().into();
    tree.put("k".into(), v(&tree));
    tree.put("l".into(), v(&1));
    let own = "{k=(this Map), l=1}";
    is(tree.to_jstring(), own);
    is(collections::unmodifiable_map(&tree).to_jstring(), own);
    is(
        tree.entry_set().to_jstring(),
        "[k={k=(this Map), l=1}, l=1]",
    );
    let keyed = HashMap::new::<V, i32>();
    keyed.put(v(&keyed), 1);
    is(keyed.to_jstring(), "{(this Map)=1}");
    let values: Map<JString, V> = TreeMap::new().into();
    values.put("k".into(), v(&values.values()));
    for map in [values.clone(), collections::unmodifiable_map(&values)] {
        is(map.to_jstring(), "{k=[(this Collection)]}");
        is(map.values().to_jstring(), "[(this Collection)]");
    }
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

/// A record of a [`Named`]: a value, whose `==` is its `equals`.
#[derive(Clone)]
struct Row(Named);

impl Object for Row {
    fn class_name(&self) -> &str {
        "Row"
    }

    fn equals(&self, other: &Row) -> bool {
        self.0.equals(&other.0)
    }

    fn hash_code(&self) -> i32 {
        self.0.hash_code()
    }

    fn to_jstring(&self) -> JString {
        format!("Row[name={}]", self.0.to_jstring()).into()
    }

    fn asks(&self) -> bool {
        self.0.asks()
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
    let optional = with(|a, i| match i {
        0 => v(&Optional::of(a.clone())),
        _ => v(&Optional::of(v(a))),
    });
    assert!(optional(0).equals(&optional(1)) && !optional(0).equals(&v(&Optional::of(1))));
    assert_eq!(tied(optional), "[Optional[a1], Optional[a1]]");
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

    let told_apart: [fn(&Named, i32) -> V; 9] = [
        |_, i| v(&named("a", i)),
        |_, i| v(&Row(named("a", i))),
        |_, i| v(&List::of([Row(named("a", i))])),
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

/// `distinct()` keeps the first of the elements that are equal, and an
/// `equals` can leave out what they differ in.
#[test]
fn distinct_stops_where_the_first_of_equal_elements_changes() {
    let mapped = |make: fn(i32) -> V| {
        let source = Set::of([0, 1, 2]).stream();
        source
            .map(move |i| Ok(make(i)))
            .distinct()
            .count()
            .or_throw()
    };
    assert_eq!(mapped(|i| v(&(i / 2))), 2);
    assert_eq!(mapped(|i| if i < 2 { V::Null } else { v(&i) }), 2);
    assert_eq!(mapped(|i| v(&List::of([i / 2]))), 2);
    let a = named("a", 1);
    let source = Set::of([0, 1, 2]).stream();
    let same = source.map(move |i| Ok(List::of([v(&a), v(&(i / 2))])));
    assert_eq!(same.distinct().count().or_throw(), 2);
    let other = stopped(|| mapped(|i| v(&named("a", i))));
    assert_eq!(other.as_deref(), Some(TIE));
    let other = stopped(|| mapped(|i| v(&List::of([named("a", i)]))));
    assert_eq!(other.as_deref(), Some(TIE));
    let fixed = Stream::of([0, 1, 2]).map(|i| Ok(named("a", i))).distinct();
    assert_eq!(fixed.to_list().or_throw().to_jstring().to_string(), "[a0]");
}

/// A map or a set that a collector fills shows what has come so far, which
/// is not the same in every run.
#[test]
fn a_collection_is_not_read_before_its_elements_have_come() {
    let why = "a map that is used before a collect in an order that changes from run to run has filled it";
    let numbers = |of: Set<i32>| of.stream();
    let into_set = |of: Set<i32>, set: Set<i32>| {
        let (seen, make) = (set.clone(), set.clone());
        let seen = numbers(of).filter(move |x| Ok(!seen.contains(&x)));
        let made = seen.collect(&collectors::to_collection(move || Ok(make.clone())));
        made.or_throw().size()
    };
    let into_map = |of: Set<i32>, map: Map<i32, i32>| {
        let (seen, make) = (map.clone(), map.clone());
        let to = collectors::to_map_in(
            Ok,
            move |_| Ok(seen.size()),
            |a: i32, _| Ok(a),
            move || Ok(make.clone()),
        );
        numbers(of).collect(&to).or_throw().size()
    };
    let (one, two) = (|| Set::of([1]), || Set::of([1, 2]));
    let sets: [fn() -> Set<i32>; 3] = [HashSet::new, LinkedHashSet::new, || {
        jvm::TreeSet::new().into()
    }];
    for set in sets {
        assert_eq!(into_set(one(), set()), 1);
        let kept = set();
        assert_eq!(
            stopped(|| into_set(two(), kept.clone())).as_deref(),
            Some(why)
        );
        assert_eq!(stopped(|| kept.size()).as_deref(), Some(why));
    }
    let maps: [fn() -> Map<i32, i32>; 2] = [HashMap::new, || TreeMap::new().into()];
    for map in maps {
        assert_eq!(into_map(one(), map()), 1);
        assert_eq!(stopped(|| into_map(two(), map())).as_deref(), Some(why));
    }
    let later = HashSet::new();
    let make = later.clone();
    let filled = numbers(two()).collect(&collectors::to_collection(move || Ok(make.clone())));
    assert!(filled.or_throw().same(&later) && later.size() == 2);
}

/// Every use of an entry moves it to the end of such a map.
#[test]
fn a_map_in_the_order_of_use_is_not_used_in_no_order() {
    let used = LinkedHashMap::with_access_order(16, 0.75, true).or_throw();
    (1..4).for_each(|i| _ = used.put(i, i));
    let get = |used: &Map<i32, i32>| {
        let used = used.clone();
        move |i| Ok(used.get(&i))
    };
    Stream::of([1, 2]).map(get(&used)).to_list().or_throw();
    assert_eq!(used.to_jstring().to_string(), "{3=3, 1=1, 2=2}");
    Set::of([3]).stream().map(get(&used)).to_list().or_throw();
    assert_eq!(used.to_jstring().to_string(), "{1=1, 2=2, 3=3}");
    let looks = used.clone();
    let looked = Set::of([1, 5])
        .stream()
        .map(move |i| Ok(looks.contains_key(&i)));
    assert_eq!(looked.collect(&collectors::to_set()).or_throw().size(), 2);
    let both = || {
        Set::of([1, 2])
            .stream()
            .map(get(&used))
            .collect(&collectors::to_set())
    };
    let why = "a use of a LinkedHashMap that keeps the order of use, in an order that changes from run to run,";
    assert_eq!(stopped(both).as_deref(), Some(why));
    // The stream is gone, and `sorted` gives an order.
    assert_eq!(used.get(&1), Some(1));
    let sorted = Set::of([1, 2]).stream().sorted().map(get(&used));
    assert_eq!(sorted.to_list().or_throw().size(), 2);
    assert_eq!(used.to_jstring().to_string(), "{3=3, 1=1, 2=2}");
    let came = LinkedHashMap::from(&Map::of([(1, 1)]));
    came.put(2, 2);
    let both = Set::of([1, 2]).stream().map(get(&came));
    assert_eq!(both.collect(&collectors::to_set()).or_throw().size(), 2);
}

/// What the comparator of a tree is asked, where the program looks at parts
/// of the tree whose size is not known.
#[test]
fn a_part_of_a_tree_asks_its_comparator_as_often_as_in_the_jdk() {
    let asked = Rc::new(RefCell::new(String::new()));
    let log = asked.clone();
    let by = Comparator::new(move |a: i32, b: i32| {
        log.borrow_mut().push_str(&format!("{a}:{b} "));
        Ok(a - b)
    });
    let (s, m) = (TreeSet::with_comparator(&by), TreeMap::with_comparator(&by));
    for i in [1, 3, 5, 7, 9] {
        s.add(i);
        m.put(i, -i);
    }
    let part = s.sub_set(&3, &8).or_throw();
    let (down, none) = (
        part.descending_set(),
        s.sub_set_between(&5, false, &6, false),
    );
    let (none, map) = (none.or_throw(), m.sub_map(&3, &8).or_throw());
    let down_map = map.descending_map();
    let hashed = |x: &[i32]| HashSet::from(&List::of(x.iter().copied()));
    let (up, back) = ("3:3 3:8 8:3 8:7 8:9 ", "8:3 8:7 8:9 7:3 3:3 3:1 ");
    let (first, nothing) = ("3:3 3:8 3:8 ", "5:3 5:7 5:5 7:6 6:3 6:7 6:5 ");
    let keys = "7:3 7:8 7:3 7:7 5:3 5:8 5:3 5:7 5:5 3:3 3:8 3:3 ";
    let puts = "3:3 3:8 3:3 5:3 5:8 5:3 5:7 5:5 ";
    let steps: [(&[&str], &dyn Fn()); 19] = [
        (&[up, up], &|| _ = ArrayList::from(&part)),
        (&[first, up, up], &|| _ = List::copy_of(&part)),
        (&[first, up, up], &|| _ = Set::copy_of(&part)),
        (&[up, puts], &|| _ = part.add_all(&List::of([3, 5]))),
        (&[up, &puts[12..]], &|| {
            _ = part.add_all(&TreeSet::from(&List::of([5])))
        }),
        (&[up, up], &|| _ = hashed(&[3, 5, 7]).equals(&part)),
        (&[up], &|| _ = Set::from(part.clone()).equals(&hashed(&[3]))),
        (&[back, back], &|| _ = ArrayList::from(&down)),
        (&[back, back], &|| _ = TreeSet::from(&down)),
        (&[back, up, back, keys], &|| _ = part.equals(&down)),
        (&[nothing, nothing], &|| _ = none.to_array()),
        (&[&nothing[..16]], &|| _ = List::copy_of(&none)),
        (&[nothing, nothing], &|| {
            _ = TreeSet::with_comparator(&by).add_all(&none)
        }),
        (&[up, up], &|| _ = ArrayList::from(&map.key_set())),
        (&[up, up], &|| _ = ArrayList::from(&map.values())),
        (&[up, up], &|| _ = ArrayList::from(&map.entry_set())),
        (&[first, back, back], &|| _ = Map::copy_of(&down_map)),
        (&[back], &|| {
            _ = Map::from(down_map.clone()).equals(&Map::of([(3, 1)]))
        }),
        (&[back, back], &|| _ = TreeMap::from(&down_map)),
    ];
    for (i, (want, step)) in steps.iter().enumerate() {
        // A change, so that no size is known.
        s.add(100);
        s.remove(&100);
        m.put(100, 0);
        m.remove(&100);
        asked.borrow_mut().clear();
        step();
        assert_eq!(*asked.borrow(), want.concat(), "step {i}");
    }
}

/// What the comparator of a tree is asked by a collection that takes no
/// element: adding walks a part of the tree, and `containsAll` of the empty
/// ones asks only whether it is empty.
#[test]
fn a_collection_that_takes_nothing_looks_at_a_part_of_a_tree_as_in_the_jdk() {
    let asked = Rc::new(RefCell::new(String::new()));
    let log = asked.clone();
    let by = Comparator::new(move |a: i32, b: i32| {
        log.borrow_mut().push_str(&format!("{a}:{b} "));
        Ok(a - b)
    });
    let (s, m) = (TreeSet::with_comparator(&by), TreeMap::with_comparator(&by));
    for i in [1, 3, 5, 7, 9] {
        s.add(i);
        m.put(i, -i);
    }
    let parts = [
        s.sub_set(&3, &8).or_throw(),
        s.sub_set_between(&5, false, &6, false).or_throw(),
    ];
    let maps = [
        m.sub_map(&3, &8).or_throw(),
        m.sub_map_between(&5, false, &6, false).or_throw(),
    ];
    let of = HashMap::from(&Map::of([(1, 1)]));
    let (list, set) = (collections::empty_list, collections::empty_set);
    let (map, one) = (collections::empty_map::<i32, i32>, || {
        collections::singleton_map(1, 1)
    });
    let seen = || collections::unmodifiable_map(&map());
    let walked = ["3:3 3:8 8:3 8:7 8:9 ", "5:3 5:7 5:5 7:6 6:3 6:7 6:5 "];
    let looked = ["3:3 3:8 3:8 ", "5:3 5:7 5:5 7:6 "];
    for (i, (part, pairs)) in parts.iter().zip(&maps).enumerate() {
        let put = |map: Map<i32, i32>| {
            map.put_all(pairs);
            false
        };
        let array = arrays::as_list(&Array::from(vec![1, 2]));
        let adds: [&dyn Fn() -> bool; 12] = [
            &|| of.key_set().add_all(part),
            &|| of.values().add_all(part),
            &|| list().add_all(part),
            &|| list().add_all_at(0, part).or_throw(),
            &|| collections::n_copies(2, 1).or_throw().add_all(part),
            &|| {
                collections::singleton_list(1)
                    .add_all_at(1, part)
                    .or_throw()
            },
            &|| set().add_all(part),
            &|| collections::singleton(1).add_all(part),
            &|| array.add_all(part),
            &|| array.add_all_at(0, part).or_throw(),
            &|| put(map()),
            &|| put(one()),
        ];
        let looks: [&dyn Fn() -> bool; 10] = [
            &|| set().contains_all(part),
            &|| list().contains_all(part),
            &|| collections::unmodifiable_set(&set()).contains_all(part),
            &|| collections::unmodifiable_collection(&set()).contains_all(part),
            &|| collections::unmodifiable_list(&list()).contains_all(part),
            &|| map().key_set().contains_all(part),
            &|| map().values().contains_all(part),
            &|| seen().key_set().contains_all(part),
            &|| seen().values().contains_all(part),
            &|| map().equals(pairs),
        ];
        let told = |step: &dyn Fn() -> bool| {
            s.add(100);
            s.remove(&100);
            m.put(100, 0);
            m.remove(&100);
            asked.borrow_mut().clear();
            let got = attempt(|| Ok(step()));
            let got = got.map_or_else(|e| e.class_name().to_string(), |x| x.to_string());
            format!("{got} {}", asked.borrow())
        };
        let refused = ["java.lang.UnsupportedOperationException", "false"][i];
        for (k, add) in adds.iter().enumerate() {
            assert_eq!(told(add), format!("{refused} {}", walked[i]), "{i} {k}");
        }
        for (k, look) in looks.iter().enumerate() {
            assert_eq!(told(look), format!("{} {}", i == 1, looked[i]), "{i} {k}");
        }
        let one_by_one = told(&|| Set::of([]).contains_all(part));
        assert_eq!(one_by_one, format!("{} {}", i == 1, walked[i]));
    }
    let both = [walked[1], looked[1]].concat();
    asked.borrow_mut().clear();
    assert!(set().equals(&parts[1]) && *asked.borrow() == both);
}

/// `part.addAll(..)` with a comparator that throws after so many calls.
#[test]
fn a_part_of_a_tree_is_filled_until_its_comparator_throws() {
    let left = Rc::new(Cell::new(-1));
    let count = left.clone();
    let by = Comparator::new(move |a: i32, b: i32| {
        count.set(count.get() - 1);
        match count.get() {
            -1 => Err(illegal_state("stop")),
            _ => Ok(a - b),
        }
    });
    let told = |calls| {
        left.set(-1);
        let s = TreeSet::with_comparator(&by);
        s.add_all(&List::of([1, 3, 5, 7, 9]));
        let part = s.sub_set(&3, &8).or_throw();
        left.set(calls);
        let added = attempt(|| Ok(part.add_all(&List::of([4, 5]))));
        let rest = left.replace(-1);
        let added = added.map_or_else(|e| e.get_message().unwrap().to_string(), |x| x.to_string());
        format!("{added} {rest} {}", s.to_jstring())
    };
    let (before, after) = ("[1, 3, 5, 7, 9]", "[1, 3, 4, 5, 7, 9]");
    assert_eq!(told(9), format!("stop -1 {before}"));
    assert_eq!(told(10), format!("stop -1 {after}"));
    assert_eq!(told(14), format!("stop -1 {after}"));
    assert_eq!(told(15), format!("true 0 {after}"));
    assert_eq!(told(16), format!("true 1 {after}"));
}

/// `c.reversed()` makes a new object each time, which equals the other ones.
#[test]
fn comparators_that_turn_round_one_comparator_are_equal() {
    let by = Comparator::new(|a: i32, b: i32| Ok(a - b));
    let (r, again) = (by.reversed(), by.reversed());
    assert!(!r.same(&again) && r.equals(&again) && r.hash_code() == again.hash_code());
    assert!(r.reversed().same(&by) && !r.equals(&by));
    assert!(!r.equals(&Comparator::new(|a: i32, b: i32| Ok(b - a)).reversed()));
}
