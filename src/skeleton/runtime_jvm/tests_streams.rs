//! The streams of the JVM runtime against JDK 25: the programs of
//! `JvmStreams.java`, and what they gave there (`expected_streams.rs`). What
//! the closures and the elements are asked goes to a log, which is part of
//! what is compared.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::collections::sweep;
use super::{Cases, Digest, Rng, js, jvm, res, rs};
use jvm::{
    Array, ArrayDeque, ArrayList, Comparator, DoubleStream, HashMap, HashSet, IntStream, Iterator,
    LinkedHashMap, LinkedHashSet, LinkedList, List, LongStream, Map, Object, OptionalDouble,
    OptionalInt, OptionalLong, OrThrow, PriorityQueue, Set, Stack, Stream, Throwable, ToCollection,
    TreeMap, TreeSet, arrays, collections, collectors, integer,
};

include!("expected_streams.rs");

pub(super) type Got = Result<String, Throwable>;

thread_local! {
    static LOG: RefCell<String> = const { RefCell::new(String::new()) };
}

pub(super) fn log(text: &str) {
    LOG.with_borrow_mut(|log| {
        log.push_str(text);
        log.push(' ');
    });
}

pub(super) fn text(x: &impl Object) -> String {
    rs(&x.to_jstring())
}

/// Writes `x` to the log, and gives it.
pub(super) fn note<T: Object>(what: &str, x: T) -> T {
    log(&format!("{what}{}", text(&x)));
    x
}

pub(super) fn call(body: impl FnOnce() -> Got) -> String {
    res(jvm::attempt(body))
}

/// What a call gave and what it asked, or `stop` for what the runtime does
/// not know.
pub(super) fn logged(body: impl FnOnce() -> Got) -> String {
    LOG.take();
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(body)));
    match got {
        Ok(got) => format!("{got}{{{}}}", LOG.take().trim()),
        Err(stop) => {
            what_stopped(&*stop);
            "stop".into()
        }
    }
}

pub(super) fn what_stopped(stop: &dyn std::any::Any) -> &str {
    let message = stop.downcast_ref::<String>().unwrap();
    let what = message.strip_suffix(" is outside rustport's JVM runtime");
    what.expect(message)
}

/// `Thing` of `JvmStreams.java`: an element that says what it is asked.
#[derive(Clone)]
pub(super) struct Thing(pub Rc<i32>);

pub(super) fn thing(n: i32) -> Thing {
    Thing(Rc::new(n))
}

impl Object for Thing {
    fn class_name(&self) -> &str {
        "JvmStreams$Thing"
    }

    fn equals(&self, other: &Thing) -> bool {
        log(&format!("{}={}", self.0, other.0));
        self.0 == other.0
    }

    fn hash_code(&self) -> i32 {
        log(&format!("#{}", self.0));
        *self.0
    }

    fn compare_to(&self, other: &Thing) -> Option<i32> {
        log(&format!("{}?{}", self.0, other.0));
        Some((*self.0 / 10).cmp(&(*other.0 / 10)) as i32)
    }

    fn same(&self, other: &Thing) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn asks(&self) -> bool {
        true
    }

    fn to_jstring(&self) -> jvm::JString {
        self.0.to_string().into()
    }
}

pub(super) fn things(numbers: impl IntoIterator<Item = i32>) -> List<Thing> {
    ArrayList::from(&List::of(numbers.into_iter().map(thing)))
}

pub(super) type Things<R> = Stream<'static, R>;

/// What is streamed, and how the collection behind it is changed.
struct Source {
    stream: Box<dyn Fn() -> Things<Thing>>,
    size: Box<dyn Fn() -> i32>,
    add: Rc<dyn Fn(Thing)>,
    remove: Rc<dyn Fn(Thing)>,
    clear: Rc<dyn Fn()>,
}

fn of(c: &impl ToCollection<Thing>, from: &impl ToCollection<Thing>) -> Source {
    let (c, from) = (c.to_collection(), from.to_collection());
    let (a, b, d, e) = (from.clone(), from.clone(), from.clone(), from);
    Source {
        stream: Box::new(move || c.stream()),
        size: Box::new(move || a.size()),
        add: Rc::new(move |x| _ = b.add(x)),
        remove: Rc::new(move |x| _ = d.remove(&x)),
        clear: Rc::new(move || e.clear()),
    }
}

fn of_map(
    stream: impl Fn() -> Things<Thing> + 'static,
    from: impl Into<Map<Thing, Thing>>,
) -> Source {
    let from = from.into();
    let (a, b, d) = (from.clone(), from.clone(), from.clone());
    Source {
        stream: Box::new(stream),
        size: Box::new(move || a.size()),
        add: Rc::new(move |x| _ = b.put(x.clone(), x)),
        remove: Rc::new(move |x| _ = d.remove(&x)),
        clear: Rc::new(move || from.clear()),
    }
}

fn view(c: &impl ToCollection<Thing>, from: impl Into<Map<Thing, Thing>>) -> Source {
    let c = c.to_collection();
    of_map(move || c.stream(), from)
}

fn entries(m: impl Into<Map<Thing, Thing>>, from: impl Into<Map<Thing, Thing>>) -> Source {
    let m = m.into();
    of_map(
        move || m.entry_set().stream().map(|e| Ok(e.get_key())),
        from,
    )
}

fn fixed(c: &impl ToCollection<Thing>) -> Source {
    let (c, size) = (c.to_collection(), c.to_collection());
    Source {
        stream: Box::new(move || c.stream()),
        size: Box::new(move || size.size()),
        add: Rc::new(|_| ()),
        remove: Rc::new(|_| ()),
        clear: Rc::new(|| ()),
    }
}

fn filled(m: impl Into<Map<Thing, Thing>>, l: &List<Thing>) {
    let m = m.into();
    for x in l {
        m.put(x.clone(), x);
    }
}

const SOURCES: i32 = 46;

fn source(kind: i32, l: &List<Thing>) -> Source {
    let end = thing(300);
    let n = l.size();
    let list = ArrayList::from(l);
    let linked = LinkedList::from(l);
    let hash_map = || {
        let m = HashMap::new();
        filled(m.clone(), l);
        m
    };
    let linked_map = || {
        let m = LinkedHashMap::new();
        filled(m.clone(), l);
        m
    };
    let tree_map = || {
        let m: TreeMap<Thing, Thing> = TreeMap::new();
        filled(m.clone(), l);
        m
    };
    let tree = || TreeSet::from(l);
    let stack = || {
        let s = Stack::new();
        s.add_all(l);
        s
    };
    let part = |of: &List<Thing>| of.sub_list(0, n - 1).unwrap();
    match kind {
        0 => of(&list, &list),
        1 => of(&linked, &linked),
        2 => {
            let s = HashSet::from(l);
            of(&s, &s)
        }
        3 => {
            let s = LinkedHashSet::from(l);
            of(&s, &s)
        }
        4 => {
            let s = tree();
            of(&s, &s)
        }
        5 => {
            let s = ArrayDeque::from(l);
            of(&s, &s)
        }
        6 => {
            let s = PriorityQueue::from(l);
            of(&s, &s)
        }
        7 => {
            let s = stack();
            of(&s, &s)
        }
        8 => fixed(&arrays::as_list(&l.to_array())),
        9 => fixed(&List::copy_of(l)),
        10 => {
            let part = part(&list);
            of(&part, &part)
        }
        11 => {
            let part = part(&linked);
            of(&part, &part)
        }
        12 => of(&list.reversed(), &list),
        13 => {
            let s = tree();
            of(&s.descending_set(), &s)
        }
        14 => {
            let s = tree();
            of(&s.head_set(&end), &s)
        }
        15 => of(&collections::unmodifiable_list(&list), &list),
        16 => {
            let s = HashSet::from(l);
            of(&collections::unmodifiable_set(&s), &s)
        }
        17 => of(&collections::unmodifiable_collection(&linked), &linked),
        18 => fixed(&collections::n_copies(3, l.at(0)).unwrap()),
        19 => fixed(&collections::singleton_list(l.at(0))),
        20 => {
            let m = hash_map();
            view(&m.key_set(), m)
        }
        21 => {
            let m = hash_map();
            view(&m.values(), m)
        }
        22 => {
            let m = linked_map();
            view(&m.key_set(), m)
        }
        23 => {
            let m = linked_map();
            view(&m.values(), m)
        }
        24 => {
            let m = tree_map();
            view(&m.key_set(), m)
        }
        25 => {
            let m = tree_map();
            view(&m.values(), m)
        }
        26 => {
            let m = tree_map();
            view(&m.head_map(&end).values(), m)
        }
        27 => {
            let m = tree_map();
            view(&m.head_map(&end).key_set(), m)
        }
        28 => {
            let m = tree_map();
            view(&m.descending_map().key_set(), m)
        }
        29 => {
            let m = tree_map();
            view(&m.descending_map().values(), m)
        }
        30 => {
            let m = LinkedHashMap::with_access_order(16, 0.75, true).unwrap();
            filled(m.clone(), l);
            view(&m.key_set(), m)
        }
        31 => fixed(&List::copy_of(l).sub_list(1, n).unwrap()),
        32 => fixed(&collections::singleton(l.at(0))),
        33 => {
            let m = hash_map();
            view(&collections::unmodifiable_map(&m).key_set(), m)
        }
        34 => {
            let m: Map<Thing, Thing> = tree_map().into();
            view(&collections::unmodifiable_map(&m).values(), m)
        }
        35 => {
            let by = Comparator::comparing_int(|x: Thing| Ok(*note("k", x).0));
            let s = TreeSet::with_comparator(&by);
            s.add_all(l);
            of(&s, &s)
        }
        36 => {
            let s = tree();
            of(&collections::unmodifiable_sorted_set(&s), &s)
        }
        37 => fixed(&collections::empty_list()),
        38 => {
            let part = part(&stack());
            of(&part, &part)
        }
        39 => {
            let s = tree();
            of(&s.descending_set().tail_set(&end), &s)
        }
        40 => {
            let m = hash_map();
            entries(m.clone(), m)
        }
        41 => {
            let m = linked_map();
            entries(m.clone(), m)
        }
        42 => {
            let m = tree_map();
            entries(m.clone(), m)
        }
        43 => {
            let m = tree_map();
            entries(m.head_map(&end), m)
        }
        44 => {
            let m = hash_map();
            entries(collections::unmodifiable_map(&m), m)
        }
        _ => fixed(&Set::of([l.at(0)])),
    }
}

/// The last operations of "as it is".
fn end_of(i: i32, s: &Things<Thing>) -> Got {
    let peek = |s: &Things<Thing>| {
        s.peek(|x| {
            note("", x);
            Ok(())
        })
    };
    Ok(match i {
        0 => text(&s.to_list()?),
        1 => text(&peek(s).count()?),
        2 => text(&s.sorted().to_list()?),
        3 => text(&s.distinct().to_list()?),
        4 => text(&s.sorted().distinct().to_list()?),
        5 => text(&s.distinct().distinct().count()?),
        6 => text(&peek(s).skip(1)?.limit(2)?.count()?),
        7 => text(&s.limit(2)?.sorted().to_list()?),
        8 => text(&s.filter(|x| Ok(*x.0 != 120)).sorted().to_list()?),
        9 => text(&s.map(Ok).sorted().to_list()?),
        10 => text(&peek(&s.sorted()).any_match(|x| Ok(*x.0 == 120))?),
        _ => {
            let mut all = String::new();
            for x in s.iterator() {
                all += &format!("{},", x.0);
            }
            all
        }
    })
}

pub(super) fn by_digit() -> Comparator<Thing> {
    Comparator::new(|a: Thing, b: Thing| {
        log(&format!("{}%{}", a.0, b.0));
        Ok(*a.0 % 10 - *b.0 % 10)
    })
}

/// Goes through a source, and changes it after the element `at`.
fn changed_on_the_way(from: &Source, how: i32, at: i32, end: i32) -> Got {
    let left = Rc::new(Cell::new(at));
    let (add, remove, clear) = (from.add.clone(), from.remove.clone(), from.clear.clone());
    let change = move |x: Thing| {
        note("", x.clone());
        if left.replace(left.get() - 1) != 0 {
            return Ok(false);
        }
        let had = LOG.with_borrow(String::len);
        match how {
            0 => add(thing(290)),
            1 => remove(x),
            2 => clear(),
            _ => remove(thing(340)),
        }
        LOG.with_borrow_mut(|log| log.truncate(had));
        Ok(true)
    };
    let s = (from.stream)();
    Ok(match end {
        0 => {
            s.for_each(|x| change(x).map(|_| ()))?;
            String::new()
        }
        1 => text(&s.any_match(|x| Ok(change(x)? && false))?),
        2 => text(&s.any_match(change)?),
        3 => text(&s.filter(move |x| Ok(!change(x)?)).to_list()?.size()),
        5 => text(&s.peek(move |x| change(x).map(|_| ())).to_list()?.size()),
        6 => {
            let s = s.peek(move |x| change(x).map(|_| ()));
            text(&s.sorted_by(&by_digit()).to_list()?.size())
        }
        _ => {
            let it = s.iterator();
            while it.has_next() {
                change(it.next()?)?;
            }
            String::new()
        }
    })
}

#[test]
fn each_source_is_walked_as_by_the_jdk() {
    let mut c = Cases::of(SOURCE_CASES);
    for kind in 0..SOURCES {
        let make = || source(kind, &things([210, 30, 120, 340, 430]));
        c.case(&format!("source {kind} as it is"), || {
            let mut all = String::new();
            for i in 0..12 {
                let from = make();
                all += &format!("{} ", logged(|| end_of(i, &(from.stream)())));
            }
            let late = make();
            let (s, t) = ((late.stream)(), (late.stream)().filter(|_| Ok(true)));
            (late.add)(thing(290));
            all += &logged(|| Ok(text(&s.to_list()?)));
            all + &logged(|| Ok(text(&t.find_first()?.map(|x| Ok(*x.0))?)))
        });
        c.case(&format!("source {kind} changed on the way"), || {
            let mut all = String::new();
            for how in 0..4 {
                for (at, end) in [0, 2, 4]
                    .into_iter()
                    .flat_map(|at| (0..7).map(move |e| (at, e)))
                {
                    let from = make();
                    let had = (from.size)();
                    let got = logged(|| changed_on_the_way(&from, how, at, end));
                    assert!(
                        got != "stop" || had != (from.size)(),
                        "{kind} {how} {at} {end}"
                    );
                    all += &format!("{got} ");
                }
                all.push('|');
            }
            all
        });
    }
    c.report();
}

pub(super) type End<T> = (&'static str, fn(&Things<T>) -> Got);

/// What stopped each of `ends`, or what it gave.
pub(super) fn stops<T: Object>(source: &dyn Fn() -> Things<T>, ends: &[End<T>]) -> Vec<String> {
    let one = |end: fn(&Things<T>) -> Got| {
        let got = std::panic::AssertUnwindSafe(|| call(|| end(&source())));
        std::panic::catch_unwind(got).unwrap_or_else(|stop| what_stopped(&*stop).to_string())
    };
    ends.iter()
        .map(|(name, end)| format!("{name}: {}", one(*end)))
        .collect()
}

#[test]
fn what_needs_an_order_stops_where_the_order_varies() {
    const NEED_AN_ORDER: &[End<i32>] = &[
        ("toList", |s| listed(s)),
        ("toArray", |s| Ok(text(&s.to_array()?.length()))),
        ("forEach", |s| {
            s.for_each(|_| Ok(())).map(|()| String::new())
        }),
        ("findFirst", |s| Ok(text(&s.find_first()?))),
        ("findAny", |s| Ok(text(&s.find_any()?))),
        ("reduce", |s| Ok(text(&s.reduce(0, |a, b| Ok(a - b))?))),
        ("iterator", |s| Ok(text(&s.iterator().next()?))),
        ("peek", |s| {
            Ok(text(&s.peek(|_| Ok(())).sorted().to_list()?))
        }),
        ("limit", |s| listed(&s.limit(1)?.sorted())),
        ("skip", |s| Ok(text(&s.skip(1)?.map_to_int(Ok).sum()?))),
        ("takeWhile", |s| {
            Ok(text(&s.take_while(|x| Ok(x < 3)).count()?))
        }),
        ("dropWhile", |s| {
            Ok(text(&s.drop_while(|x| Ok(x < 3)).count()?))
        }),
        ("sum of doubles", |s| {
            Ok(text(&s.map_to_double(|x| Ok(f64::from(x))).sum()?))
        }),
        ("sorted by a part", |s| {
            let by = Comparator::comparing_int(|x: i32| Ok(x % 2));
            listed(&s.sorted_by(&by))
        }),
        ("max by a part", |s| {
            let by = Comparator::comparing_int(|x: i32| Ok(x % 2));
            Ok(text(&s.max(&by)?))
        }),
        ("concat", |s| listed(&Stream::concat(&Stream::empty(), s))),
    ];
    let of = || Set::of([1, 2, 3, 4]).stream();
    let map = || Map::of([(1, 5), (2, 6), (3, 7)]);
    let set = "the order of this Set.of, which changes from run to run,";
    let equal = "the order of equal elements of a Set or Map without a fixed order";
    for got in stops(&of, NEED_AN_ORDER) {
        assert!(got.contains(set) || got.contains(equal), "{got}");
    }
    let keys = || map().key_set().stream();
    let values = || map().values().stream();
    let entries = || map().entry_set().stream().map(|e| Ok(e.get_value()));
    let view = || collections::unmodifiable_set(&Set::of([1, 2, 3])).stream();
    for source in [&keys as &dyn Fn() -> Things<i32>, &values, &entries, &view] {
        for got in stops(source, NEED_AN_ORDER) {
            assert!(got.contains(": the order of "), "{got}");
        }
    }
    // The hash of an array is another one in each run.
    let arrays = || {
        let set = HashSet::new();
        for i in 0..3 {
            set.add(Array::of([i]));
        }
        set.stream()
    };
    let any: &[End<Array<i32>>] = &[
        ("count", |s| {
            Ok(text(&s.filter(|a| Ok(a.at(0) > 0)).count()?))
        }),
        ("sum", |s| Ok(text(&s.map_to_int(|a| Ok(a.at(0))).sum()?))),
        ("sorted", |s| listed(&s.map(|a| Ok(a.at(0))).sorted())),
        ("map", |s| listed(&s.map(|a| Ok(a.at(0))))),
    ];
    let order = "the order of this HashMap or HashSet, which changes from run to run,";
    assert_eq!(
        stops(&arrays, any),
        [
            "count: =2".to_string(),
            "sum: =3".into(),
            "sorted: =[0, 1, 2]".into(),
            format!("map: {order}"),
        ]
    );
    // An `equals` of the program is not asked whether two are the same.
    let (same, two) = (thing(12), [thing(12), thing(12)]);
    let of = |two: [&Thing; 2]| Map::of([(1, two[0].clone()), (2, two[1].clone())]);
    let (once, twice) = (of([&same, &same]), of([&two[0], &two[1]]));
    let ends: &[End<Thing>] = &[
        ("sorted", |s| Ok(text(&s.sorted().to_list()?))),
        ("max", |s| Ok(text(&s.max(&Comparator::natural_order())?))),
        ("minBy", |s| {
            let least = collectors::min_by(&Comparator::natural_order());
            Ok(text(&s.collect(&least)?))
        }),
    ];
    LOG.take();
    assert_eq!(
        stops(&|| once.values().stream(), ends),
        [
            "sorted: =[12, 12]",
            "max: =Optional[12]",
            "minBy: =Optional[12]"
        ]
    );
    assert_eq!(
        stops(&|| twice.values().stream(), ends),
        ["sorted", "max", "minBy"].map(|what| format!("{what}: {equal}"))
    );
    assert!(!LOG.take().contains('='));
    // One element is in the same place each time.
    let one = || Set::of([1]).stream();
    assert!(
        stops(&one, NEED_AN_ORDER)
            .iter()
            .all(|got| got.contains(": ="))
    );
}

thread_local! {
    static COPIES: Cell<i32> = const { Cell::new(0) };
}

/// An element that counts its copies.
struct Counted(i32);

impl Clone for Counted {
    fn clone(&self) -> Self {
        COPIES.set(COPIES.get() + 1);
        Counted(self.0)
    }
}

impl Object for Counted {
    fn class_name(&self) -> &str {
        "Counted"
    }

    fn equals(&self, other: &Counted) -> bool {
        self.0 == other.0
    }

    fn hash_code(&self) -> i32 {
        self.0
    }

    fn compare_to(&self, other: &Counted) -> Option<i32> {
        Some(self.0.cmp(&other.0) as i32)
    }

    fn to_jstring(&self) -> jvm::JString {
        self.0.to_string().into()
    }
}

/// A stream takes the elements out of what it goes through one at a time,
/// and does not copy all of them first.
#[test]
fn a_stream_does_not_copy_its_source() {
    let list: List<Counted> = ArrayList::from(&List::of((0..1000).map(Counted)));
    let map = HashMap::new();
    let tree: TreeMap<Counted, Counted> = TreeMap::new();
    for x in &list {
        map.put(x.clone(), x.clone());
        tree.put(x.clone(), x);
    }
    let stack = Stack::new();
    stack.add_all(&list);
    let sources = [
        list.to_collection(),
        LinkedList::from(&list).to_collection(),
        stack.to_collection(),
        stack.sub_list(0, 999).unwrap().to_collection(),
        list.sub_list(0, 999).unwrap().to_collection(),
        list.reversed().to_collection(),
        List::copy_of(&list).to_collection(),
        collections::unmodifiable_list(&list).to_collection(),
        HashSet::from(&list).to_collection(),
        LinkedHashSet::from(&list).to_collection(),
        TreeSet::from(&list).to_collection(),
        ArrayDeque::from(&list).to_collection(),
        PriorityQueue::from(&list).to_collection(),
        map.key_set().to_collection(),
        map.values(),
        tree.key_set().to_collection(),
        tree.descending_map().values(),
        // How many these are no one knows without going through them.
        tree.head_map(&Counted(999)).key_set().to_collection(),
    ];
    let copies = |body: &dyn Fn()| {
        COPIES.set(0);
        body();
        COPIES.get()
    };
    for (i, c) in sources.iter().enumerate() {
        let two = || c.stream().filter(|_| Ok(true)).limit(2);
        let n = copies(&|| assert_eq!(two().unwrap().count().unwrap(), 2));
        assert!(n < 50, "source {i}, limit: {n}");
        let n = copies(&|| _ = c.stream().iterator().next().unwrap());
        assert!(n < 50, "source {i}, iterator: {n}");
        if i == sources.len() - 1 {
            break;
        }
        let n = copies(&|| assert!(c.stream().count().unwrap() > 900));
        assert!(n < 50, "source {i}, count: {n}");
    }
}

// ------------------------------------------------- what is called when

pub(super) fn nums(n: i32) -> List<i32> {
    ArrayList::from(&List::of(0..n))
}

fn by() -> Comparator<i32> {
    Comparator::new(|a: i32, b: i32| {
        log(&format!("{a}?{b}"));
        Ok(a - b)
    })
}

/// `x -> note(what, x)` for `peek`.
fn noted<T: Object>(what: &'static str) -> impl Fn(T) -> Result<(), Throwable> {
    move |x| {
        note(what, x);
        Ok(())
    }
}

type Operation = (
    &'static str,
    fn(Things<i32>) -> Result<Things<i32>, Throwable>,
);

const OPERATIONS: &[Operation] = &[
    ("map", |s| Ok(s.map(|x| Ok(note("m", x))))),
    ("filter", |s| Ok(s.filter(|x| Ok(note("f", x) > 0)))),
    ("flatMap", |s| {
        Ok(s.flat_map(|x| Ok(Stream::of([note("l", x), x + 10]))))
    }),
    ("flatMap of none", |s| {
        Ok(s.flat_map(|x| {
            Ok(match note("l", x) {
                1 => Stream::empty(),
                _ => Stream::of([x]),
            })
        }))
    }),
    ("sorted", |s| Ok(s.sorted())),
    ("sorted by", |s| Ok(s.sorted_by(&by()))),
    ("distinct", |s| Ok(s.map(|x| Ok(x / 2)).distinct())),
    ("limit", |s| s.limit(2)),
    ("limit of more", |s| s.limit(9)),
    ("limit 0", |s| s.limit(0)),
    ("skip", |s| s.skip(1)),
    ("skip of more", |s| s.skip(9)),
    ("skip and limit", |s| s.skip(1)?.limit(1)),
    ("takeWhile", |s| Ok(s.take_while(|x| Ok(note("t", x) < 2)))),
    ("dropWhile", |s| Ok(s.drop_while(|x| Ok(note("d", x) < 1)))),
    ("boxed", |s| Ok(s.map_to_int(|x| Ok(note("i", x))).boxed())),
    ("numbers", |s| {
        let ints = s
            .map_to_long(|x| Ok(note("i", x) as i64))
            .map_to_int(|x| Ok(x as i32));
        Ok(ints.as_double_stream().map_to_obj(|x| Ok(jvm::to_int(x))))
    }),
    ("concat", |s| {
        Ok(Stream::concat(&s, &nums(2).stream().peek(noted("c"))))
    }),
    ("concat first", |s| {
        Ok(Stream::concat(&nums(2).stream(), &s))
    }),
];

fn finish(end: i32, s: &Things<i32>) -> Got {
    Ok(match end {
        0 => text(&s.count()?),
        1 => text(&s.to_list()?),
        2 => rs(&arrays::to_string(&s.to_array()?)),
        3 => text(&s.find_first()?),
        4 => text(&s.any_match(|x| Ok(note("a", x) == 1))?),
        5 => text(&s.all_match(|x| Ok(note("a", x) == 0))?),
        6 => text(&s.none_match(|x| Ok(note("a", x) == 1))?),
        7 => text(&s.max(&by())?),
        8 => text(&s.reduce(0, |a, b| Ok(note("r", a + b)))?),
        9 => text(&s.sorted_by(&by().reversed()).find_first()?),
        10 => text(&s.limit(2)?.to_list()?),
        11 => {
            let twice = s.flat_map(|x| Ok(Stream::of([x, x])));
            text(&twice.limit(3)?.to_list()?)
        }
        12 => text(&s.map_to_int(Ok).sum()?),
        _ => {
            let it = s.iterator();
            log("|");
            while it.has_next() {
                log("h");
                note("n", it.next()?);
            }
            text(&it.has_next())
        }
    })
}

/// Named programs, in the order of the table.
pub(super) type Program = (&'static str, fn() -> Got);

pub(super) fn run_all(c: &mut Cases, all: &[Program]) {
    for (name, body) in all {
        c.case(name, || logged(body));
    }
}

/// Elements that may be `null`.
fn somes(elements: impl IntoIterator<Item = i32>) -> Things<Option<i32>> {
    // A 0 stands for `null`.
    Stream::of(elements.into_iter().map(|x| (x != 0).then_some(x)))
}

#[test]
fn closures_are_called_in_the_order_of_the_jdk() {
    let mut c = Cases::of(ORDER_CASES);
    for (name, op) in OPERATIONS {
        c.case(&format!("calls of {name}"), || {
            let mut all = String::new();
            for end in 0..14 {
                all += &logged(|| {
                    let from = nums(3).stream().peek(noted(""));
                    finish(end, &op(from)?.peek(noted("p")))
                });
                all.push(' ');
                all += &logged(|| {
                    let from = nums(3).stream().filter(|_| Ok(true));
                    finish(end, &op(from)?.peek(noted("p")))
                });
                all.push(' ');
            }
            all
        });
    }
    run_all(&mut c, CALLS);
    c.report();
}

const CALLS: &[Program] = &[
    ("sorted by twice", || {
        let s = nums(4).stream().sorted_by(&by()).sorted_by(&by());
        Ok(text(&s.to_list()?))
    }),
    ("sorted and limit", || {
        let s = Stream::of([3, 1, 2, 0]).sorted_by(&by());
        Ok(text(&s.limit(1)?.to_list()?))
    }),
    ("min", || Ok(text(&Stream::of([3, 1, 2, 0, 0]).min(&by())?))),
    ("max", || Ok(text(&Stream::of([3, 1, 2, 0, 3]).max(&by())?))),
    ("flatMap and findFirst", || {
        let s = Stream::of([1, 2]).flat_map(|x| Ok(Stream::of([x, x + 10]).peek(noted("i"))));
        Ok(text(&s.find_first()?))
    }),
    ("flatMap twice and findFirst", || {
        let s = Stream::of([1, 2]).flat_map(|x| {
            Ok(Stream::of([x]).flat_map(|y| Ok(Stream::of([y, y + 1, y + 2]).peek(noted("i")))))
        });
        Ok(text(&s.find_first()?))
    }),
    ("flatMap twice and limit", || {
        let s = Stream::of([1, 2]).flat_map(|x| {
            Ok(Stream::of([x, x + 5])
                .flat_map(|y| Ok(Stream::of([y, y + 1, y + 2]).peek(noted("i")))))
        });
        Ok(text(&s.limit(4)?.to_list()?))
    }),
    ("flatMap and iterator", || {
        let s = Stream::of([1, 2]).flat_map(|x| Ok(Stream::of([x, x + 10]).peek(noted("i"))));
        for x in s.iterator() {
            note("n", x);
        }
        Ok(String::new())
    }),
    ("flatMap without an end", || {
        let s = Stream::of([1, 2]).flat_map(|x| Ok(Stream::iterate(x, |y| Ok(note("g", y + 1)))));
        Ok(text(&s.limit(3)?.to_list()?))
    }),
    ("iterate", || {
        let s = Stream::iterate(1, |y| Ok(note("g", y + 1)));
        Ok(text(&s.limit(3)?.to_list()?))
    }),
    ("iterate while", || Ok(text(&iterated().to_list()?))),
    ("iterate while and find", || {
        Ok(text(&iterated().any_match(|x| Ok(x == 2))?))
    }),
    ("iterate while and count", || {
        Ok(text(&iterated().peek(noted("")).count()?))
    }),
    ("generate", || {
        let s = Stream::generate(|| Ok(note("g", 1)));
        Ok(text(&s.limit(2)?.to_list()?))
    }),
    ("generate, skip and limit", || {
        let s = Stream::generate(|| Ok(note("g", 1)));
        Ok(text(&s.skip(1)?.limit(2)?.to_list()?))
    }),
    ("generate and limit 0", || {
        let s = Stream::generate(|| Ok(note("g", 1)));
        Ok(text(&s.limit(0)?.to_list()?))
    }),
    ("limit twice", || {
        let s = nums(9).stream().peek(noted(""));
        Ok(text(&s.limit(4)?.limit(2)?.to_list()?))
    }),
    ("sorted with one", || {
        Ok(text(&Stream::of([List::<i32>::of([])]).sorted().to_list()?))
    }),
    ("sorted without an order", || {
        let s = Stream::of([List::of([1]), List::of([2])]);
        Ok(text(&s.sorted().count()?))
    }),
    ("sorted with null", || {
        Ok(text(&somes([1, 0]).sorted().to_list()?))
    }),
    ("distinct with null", || {
        Ok(text(&somes([1, 0, 1, 0, 2]).distinct().to_list()?))
    }),
    ("distinct things", || {
        let s = Stream::of([1, 17, 1, 2].map(thing));
        Ok(text(&s.distinct().to_list()?))
    }),
    ("distinct after sorted", || {
        Ok(text(&four().sorted().distinct().to_list()?))
    }),
    ("distinct after sorted by", || {
        let s = four().sorted_by(&Comparator::reverse_order());
        Ok(text(&s.distinct().to_list()?))
    }),
    ("sorted, map and distinct", || {
        Ok(text(
            &four().sorted().map(Ok).distinct().sorted().to_list()?,
        ))
    }),
    ("sorted, limit and sorted", || {
        let s = four().sorted().filter(|x| Ok(*x.0 > 1)).skip(1)?;
        Ok(text(&s.limit(2)?.sorted().to_list()?))
    }),
    ("sorted, peek, takeWhile, dropWhile and sorted", || {
        let s = Stream::of([11, 1, 2].map(thing)).sorted().peek(noted("p"));
        let s = s.take_while(|_| Ok(true)).drop_while(|_| Ok(false));
        Ok(text(&s.sorted().to_list()?))
    }),
    ("sorted, boxed and sorted", || {
        let s = Stream::of([11, 1].map(thing)).sorted();
        let s = s.map_to_int(|x| Ok(*x.0)).map_to_obj(|x| Ok(thing(x)));
        Ok(text(&s.sorted().to_list()?))
    }),
    ("concat of sorted", || {
        let s = Stream::concat(
            &Stream::of([1, 2].map(thing)).sorted(),
            &Stream::of([thing(3)]).sorted(),
        );
        Ok(text(&s.sorted().distinct().to_list()?))
    }),
    ("concat and find", || {
        let s = Stream::concat(
            &nums(2).stream().peek(noted("a")),
            &nums(2).stream().peek(noted("b")),
        );
        Ok(text(&s.find_first()?))
    }),
    ("concat of concat", || {
        let two = Stream::of([2]).filter(|x| Ok(note("f", x) > 0));
        let s = Stream::concat(&Stream::concat(&Stream::of([1]), &two), &Stream::of([3]));
        Ok(text(&s.peek(noted("")).any_match(|x| Ok(x == 2))?))
    }),
    ("distinct with one", || {
        Ok(text(&Stream::of([thing(1)]).distinct().to_list()?))
    }),
    ("distinct with a list of one", || {
        let two = List::of([thing(5), thing(6)]);
        let lists = [
            List::of([thing(1)]),
            List::of([thing(2), thing(3)]),
            Stream::of([thing(4)]).to_list()?,
            two.sub_list(1, 2)?,
        ];
        let mut all = String::new();
        for l in lists {
            all += &listed(&l.stream().distinct())?;
        }
        Ok(all)
    }),
    ("sorted keys of views", || {
        let m: TreeMap<Thing, Thing> = TreeMap::new();
        filled(m.clone(), &things([30, 20, 10]));
        let s = collections::unmodifiable_sorted_map(&m);
        let t = TreeSet::with_comparator(&Comparator::natural_order());
        t.add_all(&m.key_set());
        LOG.take();
        let map: Map<Thing, Thing> = m.into();
        let keys = s.entry_set().stream().map(|e| Ok(e.get_key()));
        Ok([
            listed(
                &collections::unmodifiable_map(&map)
                    .key_set()
                    .stream()
                    .sorted(),
            )?,
            listed(&s.key_set().stream().sorted())?,
            text(&note("|", s.values().stream().sorted().to_list()?)),
            text(&note("|", keys.sorted().to_list()?)),
            listed(&t.stream().sorted())?,
            {
                let one = Set::copy_of(&t.head_set(&thing(15)));
                text(&note("|", one.stream().sorted().to_list()?))
            },
        ]
        .concat())
    }),
    ("an exception of an index", || {
        let mut all = String::new();
        for kind in [0, 1, 7, 10, 11, 38] {
            for class in [
                "java.lang.IndexOutOfBoundsException",
                "java.lang.ArrayIndexOutOfBoundsException",
                "java.lang.StringIndexOutOfBoundsException",
                "java.lang.IllegalStateException",
            ] {
                let s = || (source(kind, &things([1, 2, 3])).stream)();
                let e = || Throwable::new(class, "x");
                all += &call(|| s().for_each(|_| Err(e())).map(|()| String::new()));
                all += &call(|| Ok(text(&s().any_match(|_| Err(e()))?)));
                all.push(' ');
            }
        }
        Ok(all)
    }),
    ("sets without an order", || {
        let set = Set::of([1, 2, 3, 4]);
        let s = || set.stream();
        let changed = s().map(|x| Ok(x * 2 % 5)).filter(|x| Ok(x > 1));
        let ints = || s().map_to_int(Ok);
        Ok([
            text(&s().count()?),
            text(&s().sorted().to_list()?),
            text(&changed.sorted_by(&Comparator::reverse_order()).to_list()?),
            text(&ints().sum()?),
            text(&ints().summary_statistics()?),
            text(&s().any_match(|x| Ok(x > 5))?),
            text(&s().all_match(|x| Ok(x < 5))?),
            text(&s().none_match(|x| Ok(x > 5))?),
            text(&s().filter(|x| Ok(x > 2)).count()?),
            text(&s().map_to_long(|x| Ok(x as i64)).average()?),
            text(&ints().max()?),
            text(&s().sorted().limit(2)?.to_list()?),
            text(&s().distinct().sorted().find_first()?),
        ]
        .concat())
    }),
    ("a map to null", || {
        Ok(text(&Stream::of([1]).map(|_| Ok(None::<i32>)).to_list()?))
    }),
    ("the first is null", || {
        Ok(text(&somes([0, 1]).find_first()?))
    }),
    ("any is null", || Ok(text(&somes([0, 1]).find_any()?))),
    ("the greatest is null", || {
        let by = Comparator::nulls_first(&by());
        Ok(text(&somes([0]).max(&by)?))
    }),
    ("reduce to null", || {
        Ok(text(&somes([1, 2]).reduce_all(|_, _| Ok(None))?))
    }),
    ("reduce", || {
        Ok(text(&Stream::of([1, 2, 3]).reduce_all(adding)?))
    }),
    ("reduce of none", || {
        Ok(text(&Stream::empty().reduce_all(adding)?))
    }),
    ("reduce from", || {
        Ok(text(&Stream::of([1, 2, 3]).reduce(10, adding)?))
    }),
    ("reduce to another type", || {
        let add = |a: jvm::JString, b| Ok(note("r", a.concat(jvm::string_of(&b))));
        let sum = Stream::of([1, 2, 3]).fold("x".into(), add)?;
        Ok(rs(&sum))
    }),
    ("forEachOrdered", || {
        Stream::of([2, 1]).for_each_ordered(noted(""))?;
        Ok(String::new())
    }),
    ("an exception on the way", || {
        let s = Stream::of([1, 2, 3]).map(|x| jvm::div(note("", x), x - 2));
        Ok(text(&s.to_list()?))
    }),
    ("an exception inside flatMap", || {
        let s = Stream::of([1, 2, 3])
            .flat_map(|x| Ok(Stream::of([x, 2]).map(move |y| jvm::div(note("", y), x - 2))));
        Ok(text(&s.to_list()?))
    }),
    ("all of none", || {
        let s = Stream::<i32>::empty;
        Ok([
            text(&s().any_match(|_| Ok(true))?),
            text(&s().all_match(|_| Ok(false))?),
            text(&s().none_match(|_| Ok(true))?),
            text(&s().count()?),
            text(&s().find_first()?),
            text(&s().to_list()?),
        ]
        .concat())
    }),
    ("of an array that changes", || {
        let a = Array::of([1, 2, 3]);
        let (s, t) = (arrays::stream(&a), arrays::stream(&a));
        a.put(1, 5);
        let peeked = s.peek(|_| a.set(2, 7)).to_list()?;
        Ok(text(&peeked) + &text(&t.to_list()?))
    }),
];

fn iterated() -> Things<i32> {
    Stream::iterate_while(1, |x| Ok(note("h", x) < 3), |y| Ok(note("g", y + 1)))
}

fn four() -> Things<Thing> {
    Stream::of([11, 1, 2, 1].map(thing))
}

fn adding(a: i32, b: i32) -> Result<i32, Throwable> {
    Ok(note(&format!("r{a},"), b) + a)
}

// ----------------------------------------------------- a stream as a value

#[test]
fn a_stream_is_used_once_as_in_the_jdk() {
    let mut c = Cases::of(STATE_CASES);
    run_all(&mut c, STATES);
    c.report();
}

fn stream<T: Object>(s: impl FnOnce() -> Result<Stream<'static, T>, Throwable>) -> String {
    call(|| s().map(|_| "a stream".into()))
}

fn counted(s: &Things<i32>) -> String {
    call(|| Ok(text(&s.count()?)))
}

const STATES: &[Program] = &[
    ("limit of a negative", || {
        nums(5).stream().limit(-1).map(|_| String::new())
    }),
    ("skip of a negative", || {
        nums(5).stream().skip(-1).map(|_| String::new())
    }),
    ("a refused limit leaves the stream", || {
        let s = nums(5).stream();
        let refused = stream(|| s.limit(-1)) + &stream(|| s.skip(-7));
        Ok(refused + &text(&s.count()?))
    }),
    ("used twice", || {
        let s = nums(5).stream();
        Ok([
            text(&s.count()?),
            counted(&s),
            call(|| Ok(text(&s.to_list()?))),
            stream(|| Ok(s.map(Ok))),
            call(|| Ok(text(&s.iterator()))),
            stream(|| s.limit(1)),
            stream(|| Ok(s.sorted())),
        ]
        .concat())
    }),
    ("used by an operation", || {
        let s = nums(5).stream();
        let t = s.map(Ok);
        let used = counted(&s) + &stream(|| Ok(s.filter(|_| Ok(true))));
        Ok(used + &text(&t.count()?) + &counted(&t))
    }),
    ("used and failed", || {
        let s = nums(5).stream();
        let failed = call(|| Ok(text(&s.map(|x| jvm::div(x, 0)).to_list()?)));
        Ok(failed + &counted(&s))
    }),
    ("closed", || {
        let (s, t, v) = (nums(5).stream(), nums(5).stream(), nums(5).stream());
        let (u, w) = (t.map(Ok), v.map(Ok));
        s.close();
        s.close();
        t.close();
        w.close();
        Ok([
            counted(&s),
            call(|| Ok(text(&u.map(Ok).count()?))),
            counted(&w),
            call(|| Ok(text(&u.iterator()))),
        ]
        .concat())
    }),
    ("skip of 0", || {
        let s = nums(3).stream();
        let i = IntStream::of([1, 2]);
        let first = text(&s.skip(0)?.same(&s)) + &text(&s.count()?);
        Ok(first + &text(&i.skip(0)?.same(&i)) + &text(&i.sum()?))
    }),
    ("the same stream", || {
        let (s, u) = (nums(3).stream(), nums(3).stream());
        let t = s.clone();
        Ok([s.same(&t), s.same(&u), s.equals(&t), s.equals(&u)]
            .map(|b| b.to_string())
            .concat())
    }),
    ("concat of a used one", || {
        let (a, b) = (nums(2).stream(), nums(2).stream());
        a.count()?;
        Ok([
            stream(|| Ok(Stream::concat(&a, &b))),
            counted(&b),
            stream(|| Ok(Stream::concat(&nums(1).stream(), &a))),
        ]
        .concat())
    }),
    ("concat with itself", || {
        let a = nums(2).stream();
        Ok(stream(|| Ok(Stream::concat(&a, &a))) + &counted(&a))
    }),
    ("concat uses both", || {
        let (a, b) = (nums(2).stream(), nums(1).stream());
        let c = Stream::concat(&a, &b);
        Ok(counted(&a) + &counted(&b) + &text(&c.to_list()?))
    }),
    ("concat and a list that grows", || {
        let mut all = String::new();
        for kind in [0, 1, 2, 3, 4, 5, 6, 7, 12, 14, 15, 20, 24] {
            for op in 0..4 {
                let from = source(kind, &things([10, 120]));
                let first = (from.stream)();
                let first = match op {
                    1 => first.map(Ok),
                    3 => first.filter(|_| Ok(true)),
                    _ => first,
                };
                let five = Stream::of([thing(5)]);
                let s = match op {
                    2 => Stream::concat(&five, &first),
                    _ => Stream::concat(&first, &five),
                };
                (from.add)(thing(290));
                let had = LOG.take();
                let got = logged(|| Ok(text(&s.to_list()?)));
                all += got.split('{').next().unwrap();
                all.push(' ');
                let asked = got
                    .split_once('{')
                    .map_or("", |(_, log)| log.trim_end_matches('}'));
                LOG.set([had.trim(), asked].join(" ").trim().to_string() + " ");
            }
        }
        Ok(all)
    }),
    ("a part of a list that is changed", || {
        let mut all = String::new();
        for kind in 0..3 {
            let l: List<Thing> = match kind {
                0 => ArrayList::new(),
                1 => LinkedList::new().into(),
                _ => Stack::new().into(),
            };
            l.add_all(&things([1, 2, 3]));
            let (part, other) = (l.sub_list(0, 2)?, l.sub_list(1, 3)?);
            let s = part.stream();
            l.add(thing(4));
            all += &call(|| Ok(text(&part.stream().count()?)));
            all += &call(|| {
                Ok(String::from(if part.stream().same(&s) {
                    "same"
                } else {
                    ""
                }))
            });
            all += &call(|| Ok(text(&s.count()?)));
            all += &call(|| Ok(text(&other.stream().any_match(|_| Ok(true))?)));
            all.push(' ');
        }
        Ok(all)
    }),
    ("flatMap of a used one", || {
        let a = nums(2).stream();
        let s = Stream::of([1, 2]).flat_map(move |_| Ok(a.clone()));
        Ok(text(&s.to_list()?))
    }),
    ("the list of toList", || {
        let l = somes([1, 0]).to_list()?;
        let (none, whole) = (somes([]).to_list()?, somes([1, 2, 3]).to_list()?);
        let of = List::of([1, 2, 3].map(Some));
        let refused = |what: &dyn Fn()| {
            call(|| {
                what();
                Ok(String::new())
            })
        };
        Ok([
            text(&l),
            text(&l.contains(&None)),
            text(&whole.contains(&None)),
            text(&none.contains(&None)),
            text(&whole.index_of(&None)),
            refused(&|| _ = l.add(Some(3))),
            refused(&|| _ = none.remove(&None)),
            refused(&|| whole.sort_natural()),
            refused(&|| none.clear()),
            text(&whole.equals(&of)),
            text(&of.equals(&whole)),
            text(&whole.hash_code()),
            text(&whole.sub_list(1, 3)?),
            l.class_name().to_string(),
            none.class_name().to_string(),
            call(|| Ok(text(&whole.get(3)?))),
            call(|| Ok(text(&List::copy_of(&l)))),
            text(&List::copy_of(&whole)),
            call(|| Ok(text(&whole.sub_list(0, 2)?.set(0, Some(1))?))),
            text(&whole.reversed()),
            text(&l.sub_list(1, 2)?.contains(&None)),
            text(&whole.sub_list(1, 2)?.contains(&None)),
        ]
        .concat())
    }),
    ("the array of toArray", || {
        let a = Stream::of([3, 1, 2]).filter(|x| Ok(x > 1)).to_array()?;
        a.set(0, 9)?;
        let letters = Stream::of(["a", "b"].map(jvm::JString::new)).to_array()?;
        let range = IntStream::range(0, 3).to_array()?;
        Ok(rs(&arrays::to_string(&a)) + &text(&letters.length()) + &rs(&arrays::to_string(&range)))
    }),
    ("an iterator", || {
        let it: Iterator<i32> = nums(2).stream().filter(|x| Ok(x > 0)).iterator();
        Ok([
            text(&it.next()?),
            text(&it.has_next()),
            call(|| Ok(text(&it.next()?))),
            call(|| it.remove().map(|()| String::new())),
            text(&it.has_next()),
        ]
        .concat())
    }),
    ("an iterator after an exception", || {
        let tens = Stream::of([1, 2, 3]).flat_map(|x| {
            let three = Stream::of([x * 10, x * 10 + 1, x * 10 + 2]);
            Ok(three.map(|y| refuse(y, 22)))
        });
        let some = |numbers: &[i32]| Stream::of(numbers.to_vec()).map(|x| refuse(x, 2));
        let used = Stream::of([1]);
        used.count()?;
        // This exception does not come as a result, here and after `sorted()`.
        let again = used.clone();
        let sorted = Stream::of([3, 1, 2]).sorted().peek(move |x| match x {
            2 => again.skip(1).map(drop),
            _ => Ok(()),
        });
        let uses = Stream::of([1, 2]).flat_map(move |x| {
            let used = used.clone();
            let three = Stream::of([x * 10, x * 10 + 1, x * 10 + 2]);
            Ok(three.peek(move |y| match y {
                12 => used.skip(1).map(drop),
                _ => Ok(()),
            }))
        });
        Ok([
            go_on(&uses.iterator()),
            go_on(&some(&[1, 2, 3, 4]).iterator()),
            go_on(&tens.iterator()),
            go_on(
                &Stream::of([3, 1, 2])
                    .sorted()
                    .map(|x| refuse(x, 2))
                    .iterator(),
            ),
            go_on(&sorted.iterator()),
            go_on(&Stream::concat(&some(&[1, 2, 3]), &Stream::of([8, 9])).iterator()),
        ]
        .concat())
    }),
    (
        "an iterator after an exception behind what counts or keeps",
        || {
            let used = Stream::of([1]);
            used.count()?;
            let texts = Stream::of(["1", "2", "x", "4", "5"].map(js));
            let peeks = |s: Things<i32>, n| {
                let mut one = once(n);
                s.peek(move |x| one(x).map(drop))
            };
            let all = || Stream::of([3, 1, 2]);
            let mut two = once(2);
            let four = || Stream::of([4, 3, 1, 2]);
            let down = Comparator::reverse_order();
            let range = |n| IntStream::range(0, n).boxed();
            let known = range(5).distinct().peek(|_| Ok(()));
            Ok([
                go_on(&texts.limit(3)?.map(integer::parse_int).iterator()),
                go_on(
                    &IntStream::range(0, 9)
                        .limit(4)?
                        .map(|x| jvm::div(6, 3 - x))
                        .iterator(),
                ),
                // This exception does not come as a result.
                go_on(
                    &Stream::of([1, 2, 3, 4])
                        .skip(1)?
                        .limit(2)?
                        .peek(move |x| match x {
                            3 => used.skip(1).map(drop),
                            _ => Ok(()),
                        })
                        .iterator(),
                ),
                go_on(&all().sorted().filter(once(2)).sorted_by(&down).iterator()),
                go_on(&all().sorted_by(&down).distinct().filter(once(2)).iterator()),
                go_on(
                    &Stream::of([3, 1, 2, 1])
                        .sorted()
                        .distinct()
                        .filter(once(2))
                        .iterator(),
                ),
                go_on(&peeks(all().sorted(), 2).sorted_by(&down).iterator()),
                go_on(&peeks(all().sorted(), 1).sorted_by(&down).iterator()),
                go_on(
                    &peeks(four().sorted().limit(3)?, 2)
                        .sorted_by(&down)
                        .iterator(),
                ),
                go_on(
                    &peeks(four().sorted().skip(1)?, 2)
                        .sorted_by(&down)
                        .iterator(),
                ),
                go_on(
                    &IntStream::of([3, 1, 2])
                        .sorted()
                        .peek(move |x| two(x).map(drop))
                        .sorted()
                        .iterator(),
                ),
                go_on(
                    &peeks(range(3).distinct().sorted_by(&down), 2)
                        .sorted()
                        .iterator(),
                ),
                go_on(
                    &peeks(known.limit(4)?.sorted_by(&down), 2)
                        .sorted()
                        .iterator(),
                ),
            ]
            .concat())
        },
    ),
    ("an iterator of a list that grows", || {
        let (l, plain) = (nums(4), nums(4));
        let (it, other) = (l.stream().map(Ok).iterator(), plain.stream().iterator());
        let first = text(&it.next()?) + &text(&other.next()?);
        l.add(9);
        plain.add(9);
        Ok(first + &go_on(&it) + &go_on(&other))
    }),
    ("closed while its size is asked", || {
        type Entries = Stream<'static, jvm::Entry<i32, i32>>;
        let asked: Rc<RefCell<Option<Entries>>> = Rc::default();
        let seen = asked.clone();
        let m: TreeMap<i32, i32> = TreeMap::with_comparator(&Comparator::new(move |a: i32, b| {
            let stream = seen.borrow().clone();
            if let Some(stream) = stream {
                log("close");
                stream.close();
            }
            Ok(a - b)
        }));
        for i in 0..9 {
            m.put(i, i);
        }
        let part = || m.sub_map(&2, &7).map(|part| part.entry_set().stream());
        let (count, list) = (part()?, part()?);
        asked.replace(Some(count.clone()));
        let n = count.count()?;
        asked.replace(Some(list.clone()));
        Ok(text(&n) + &listed(&list)?)
    }),
    ("sorted with too many", || {
        let down = |n| LongStream::range(0, n).map(|x: i64| Ok(-x));
        let by = Comparator::reverse_order();
        Ok([
            call(|| Ok(text(&down(i32::MAX as i64 - 8).sorted().find_first()?))),
            call(|| Ok(text(&down(1 << 31).boxed().sorted_by(&by).find_first()?))),
            call(|| Ok(text(&down(1 << 40).sorted().to_array()?.length()))),
            text(&down(1 << 31).sorted().count()?),
            text(&LongStream::range(0, 1 << 31).sorted().find_first()?),
        ]
        .concat())
    }),
];

fn refuse(x: i32, refused: i32) -> Result<i32, Throwable> {
    match x == refused {
        true => Err(Throwable::new(
            "java.lang.IllegalStateException",
            format!("at {x}"),
        )),
        false => Ok(x),
    }
}

/// True, after an exception for the first x that is n.
fn once(n: i32) -> impl FnMut(i32) -> Result<bool, Throwable> {
    let mut was = false;
    move |x| {
        if x != n || std::mem::replace(&mut was, true) {
            return Ok(true);
        }
        refuse(x, n).map(|_| true)
    }
}

/// What an iterator says when it is asked on after what it threw.
fn go_on(it: &Iterator<i32>) -> String {
    let next = || match it.has_next() {
        true => Ok(text(&it.next()?)),
        false => Ok("end".to_owned()),
    };
    let all: Vec<String> = (0..12).map(|_| call(next) + " ").collect();
    format!("|{}", all.concat())
}

/// The JDK has no array for so many elements, whatever the memory. An array
/// here holds fewer than 3: the same rule without the gigabytes.
#[test]
fn a_stream_of_more_than_an_array_holds_is_refused() {
    let said = |r: Result<usize, Throwable>| match r {
        Ok(n) => n.to_string(),
        Err(e) => rs(&e.to_jstring()),
    };
    let memory = "java.lang.OutOfMemoryError: Java heap space";
    let size = "java.lang.IllegalArgumentException: Stream size exceeds max array size";
    let known = |n: i32| Stream::of((0..n).collect::<Vec<i32>>());
    let counted = |n| known(n).filter(|_| Ok(true));
    let asked = Rc::new(Cell::new(0));
    for (n, array, sorted) in [(2, "2", "2"), (3, memory, size), (4, memory, size)] {
        let seen = asked.clone();
        seen.set(0);
        let noted = known(n).map(move |x| {
            seen.set(seen.get() + 1);
            Ok(x)
        });
        assert_eq!(said(jvm::for_tests::length_within(&noted, 3)), array);
        // A known size is refused before the first element.
        assert_eq!(asked.get(), if n < 3 { n } else { 0 });
        assert_eq!(said(jvm::for_tests::sorted_within(&known(n), 3)), sorted);
        assert_eq!(said(jvm::for_tests::length_within(&counted(n), 3)), array);
        assert_eq!(said(jvm::for_tests::sorted_within(&counted(n), 3)), array);
    }
    assert_eq!(jvm::for_tests::MOST_OF_A_STREAM, i32::MAX as i64 - 8);
}

/// A loop makes such a stream, and the JDK runs one of 50,000 operations. To
/// give it up takes no stack for each of them, and to run it takes less than
/// a program has.
#[test]
fn a_stream_of_many_operations_is_given_up() {
    let long = |n: i32| {
        let mut s = Stream::of([1, 2]);
        for i in 0..n {
            s = match i % 4 {
                0 => s.map(|x| Ok(x + 1)),
                1 => s.filter(|_| Ok(true)),
                2 => s.sorted_by(&Comparator::natural_order()),
                _ => s.flat_map(|x| Ok(Stream::of([x]))),
            };
        }
        s
    };
    let small = std::thread::Builder::new().stack_size(256 << 10);
    let given_up = small.spawn(move || {
        drop(long(100_000));
        let kept = long(100_000);
        let shared = kept.map(Ok);
        drop(kept);
        drop(shared);
    });
    given_up.unwrap().join().unwrap();
}

// ------------------------------------------------------------ numbers

#[test]
fn number_streams_match_the_jdk() {
    let mut c = Cases::of(NUMBER_CASES);
    run_all(&mut c, NUMBERS);
    c.report();
}

fn listed<T: Object>(s: &Things<T>) -> Got {
    Ok(text(&s.to_list()?))
}

fn no() -> Result<Throwable, Throwable> {
    Ok(Throwable::new("java.lang.IllegalStateException", "no"))
}

fn named(x: &impl Object) -> jvm::JString {
    jvm::JString::new("n").concat(x.to_jstring())
}

const NUMBERS: &[Program] = &[
    ("ranges", || {
        let (max, min) = (i32::MAX, i32::MIN);
        let factorial = LongStream::range_closed(1, 20).reduce(1, |a, b| Ok(a * b))?;
        Ok([
            listed(&IntStream::range(2, 5).boxed())?,
            listed(&IntStream::range_closed(2, 5).boxed())?,
            text(&IntStream::range(5, 2).count()?),
            text(&IntStream::range_closed(5, 5).sum()?),
            text(&IntStream::range_closed(5, 4).sum()?),
            listed(&IntStream::range_closed(max - 1, max).boxed())?,
            text(&IntStream::range(min, max).count()?),
            text(&IntStream::range_closed(min, max).count()?),
            listed(&LongStream::range(1 << 40, (1 << 40) + 2).boxed())?,
            listed(&LongStream::range_closed(i64::MAX - 1, i64::MAX).boxed())?,
            text(&factorial),
            text(&LongStream::range(3, 1).count()?),
        ]
        .concat())
    }),
    ("count of a range", || {
        let s = IntStream::range(0, 4).peek(noted(""));
        Ok(text(&s.map_to_obj(|x| Ok(note("m", x))).count()?))
    }),
    ("empty ones", || {
        let (i, l, d) = (IntStream::empty, LongStream::empty, DoubleStream::empty);
        Ok([
            text(&i().sum()?),
            text(&i().average()?),
            text(&i().max()?),
            text(&i().find_first()?),
            text(&l().sum()?),
            text(&l().min()?),
            text(&l().average()?),
            text(&d().sum()?),
            text(&d().average()?),
            text(&d().max()?),
            text(&i().reduce(7, |a, b| Ok(a + b))?),
            text(&i().reduce_all(|a, b| Ok(a + b))?),
            text(&i().all_match(|_| Ok(false))?),
        ]
        .concat())
    }),
    ("one of each", || {
        Ok([
            text(&IntStream::of([7]).max()?),
            text(&LongStream::of([7]).min()?),
            text(&DoubleStream::of([7.0]).average()?),
            text(&IntStream::of([7, 8]).average()?),
            text(&LongStream::of([7]).find_first()?),
            text(&DoubleStream::of([7.0]).find_first()?),
            text(&IntStream::of([3]).find_any()?),
        ]
        .concat())
    }),
    ("sums that wrap", || {
        let (int, long) = (i32::MAX, i64::MAX);
        Ok([
            text(&IntStream::of([int, 1]).sum()?),
            text(&LongStream::of([long, 1]).sum()?),
            text(&IntStream::of([int, int]).average()?),
            text(&LongStream::of([long, long]).average()?),
            text(&IntStream::of([int, int]).summary_statistics()?),
            text(&LongStream::of([long, 1]).summary_statistics()?),
            text(&IntStream::of([int, 1]).as_long_stream().sum()?),
        ]
        .concat())
    }),
    ("sums of doubles", || {
        let of = |x: &[f64]| DoubleStream::of(x.to_vec());
        let infinity = f64::INFINITY;
        Ok([
            text(&of(&[0.1, 0.2, 0.3]).sum()?),
            text(&of(&[1.0, 1e100, 1.0, -1e100]).sum()?),
            text(&of(&[-0.0]).sum()?),
            text(&of(&[-0.0, -0.0]).average()?),
            text(&of(&[infinity, 1.0]).sum()?),
            text(&of(&[infinity, -infinity]).sum()?),
            text(&of(&[1e308, 1e308, -1e308]).sum()?),
            text(&of(&[f64::NAN, 1.0]).sum()?),
            text(&of(&[1e308, 1e308]).average()?),
            text(&of(&[-infinity, 1e308]).average()?),
        ]
        .join(" "))
    }),
    ("the greatest of doubles", || {
        Ok([
            text(&DoubleStream::of([1.0, f64::NAN, 2.0]).max()?),
            text(&DoubleStream::of([1.0, f64::NAN]).min()?),
            text(&DoubleStream::of([0.0, -0.0]).min()?),
            text(&DoubleStream::of([-0.0, 0.0]).max()?),
            text(&DoubleStream::of([-1.0, -2.0]).max()?),
        ]
        .concat())
    }),
    ("distinct doubles", || {
        let s = DoubleStream::of([0.0, -0.0, f64::NAN, 1.0, f64::NAN, 0.0]);
        listed(&s.distinct().boxed())
    }),
    ("sorted doubles", || {
        let s = DoubleStream::of([0.0, -0.0, f64::NAN, 1.0, f64::NEG_INFINITY]);
        listed(&s.sorted().boxed())
    }),
    ("statistics", || {
        Ok([
            text(&IntStream::of([1, 2, 4]).summary_statistics()?),
            text(&IntStream::of([]).summary_statistics()?),
            text(&LongStream::of([5, -6]).summary_statistics()?),
            text(&LongStream::empty().summary_statistics()?),
            text(&DoubleStream::of([0.1, 0.2]).summary_statistics()?),
            text(&DoubleStream::empty().summary_statistics()?),
            text(&DoubleStream::of([1e10, f64::NAN]).summary_statistics()?),
            text(&DoubleStream::of([-0.0]).summary_statistics()?),
        ]
        .concat())
    }),
    ("the parts of statistics", || {
        let i = IntStream::of([1, 2, 4]).summary_statistics()?;
        let none = IntStream::empty().summary_statistics()?;
        let l = LongStream::of([1, 2, 5]).summary_statistics()?;
        let d = DoubleStream::of([0.1, 0.2, 0.3]).summary_statistics()?;
        let zero = DoubleStream::empty().summary_statistics()?;
        let ints = [
            text(&i.get_count()),
            text(&i.get_sum()),
            text(&i.get_min()),
            text(&i.get_max()),
            text(&i.get_average()),
            text(&none.get_average()),
            text(&none.get_min()),
            text(&none.get_max()),
        ];
        let longs = [
            text(&l.get_count()),
            text(&l.get_sum()),
            text(&l.get_min()),
            text(&l.get_max()),
            text(&l.get_average()),
        ];
        let doubles = [
            text(&d.get_count()),
            text(&d.get_sum()),
            text(&d.get_min()),
            text(&d.get_max()),
            text(&d.get_average()),
            text(&zero.get_min()),
            text(&zero.get_max()),
            text(&zero.get_sum()),
        ];
        Ok([ints.join(","), longs.join(","), doubles.join(",")].join(";"))
    }),
    ("an optional int", || {
        let (some, none) = (OptionalInt::of(3), OptionalInt::empty());
        some.if_present(noted(""))?;
        none.if_present(noted(""))?;
        Ok([
            text(&some),
            text(&none),
            text(&some.is_present()),
            text(&none.is_present()),
            text(&some.is_empty()),
            text(&none.is_empty()),
            text(&some.get_as_int()?),
            call(|| Ok(text(&none.get_as_int()?))),
            text(&some.or_else(5)),
            text(&none.or_else(5)),
            text(&some.or_else_get(|| Ok(note("g", 6)))?),
            text(&none.or_else_get(|| Ok(note("g", 6)))?),
            text(&some.or_else_throw()?),
            call(|| Ok(text(&none.or_else_throw()?))),
            call(|| Ok(text(&none.or_else_throw_with(no)?))),
            text(&some.or_else_throw_with(no)?),
            text(&some.equals(&OptionalInt::of(3))),
            text(&some.equals(&none)),
            text(&some.hash_code()),
            text(&none.hash_code()),
        ]
        .concat())
    }),
    ("other optional numbers", || {
        let (some, none) = (OptionalLong::of(1 << 40), OptionalLong::empty());
        let (x, nothing) = (OptionalDouble::of(-0.0), OptionalDouble::empty());
        some.if_present(noted(""))?;
        x.if_present(noted(""))?;
        let nan = || OptionalDouble::of(f64::NAN);
        Ok([
            text(&some),
            text(&none),
            text(&some.get_as_long()?),
            call(|| Ok(text(&none.get_as_long()?))),
            text(&none.or_else(5)),
            call(|| Ok(text(&none.or_else_throw()?))),
            text(&some.hash_code()),
            text(&x),
            text(&nothing),
            text(&x.get_as_double()?),
            call(|| Ok(text(&nothing.get_as_double()?))),
            text(&nothing.or_else(5.0)),
            call(|| Ok(text(&nothing.or_else_throw_with(no)?))),
            text(&x.equals(&OptionalDouble::of(0.0))),
            text(&nan().equals(&nan())),
            text(&x.hash_code()),
            text(&nothing.hash_code()),
        ]
        .concat())
    }),
    ("parts of arrays", || {
        let a = Array::of([1, 2, 3]);
        let s = Array::of(["a", "b", "c"].map(jvm::JString::new));
        let refused = |from, to| {
            let part = arrays::int_stream_range(&a, from, to);
            call(|| part.map(|_| String::new()))
        };
        Ok([
            text(&arrays::int_stream_range(&a, 1, 3)?.sum()?),
            text(&arrays::int_stream_range(&a, 1, 1)?.count()?),
            refused(1, 4),
            refused(-1, 2),
            refused(2, 1),
            refused(5, 4),
            listed(&arrays::stream_range(&s, 1, 3)?)?,
            stream(|| arrays::stream_range(&s, 0, 4)),
            text(&arrays::long_stream(&Array::of([1, 2])).sum()?),
            text(&arrays::double_stream(&Array::of([1.0, 2.0])).sum()?),
        ]
        .concat())
    }),
    ("iterate and generate", || {
        let double = |x| Ok(note("g", x * 2));
        let threes = LongStream::iterate(1, |x| Ok(x * 3));
        Ok([
            text(&IntStream::iterate(1, double).limit(4)?.sum()?),
            text(&IntStream::iterate_while(1, |x| Ok(note("h", x) < 9), double).sum()?),
            listed(&threes.limit(4)?.boxed())?,
            text(&LongStream::iterate_while(1, |x| Ok(x < 20), |x| Ok(x * 3)).count()?),
            text(&IntStream::generate(|| Ok(note("s", 3))).limit(2)?.sum()?),
        ]
        .concat())
    }),
    ("operations of int", || {
        let of = |x: [i32; 2]| IntStream::of(x);
        let sum = IntStream::concat(&of([1, 2]), &IntStream::of([3]));
        let sum = sum.map(|x| Ok(x * 2)).filter(|x| Ok(x > 2)).peek(noted(""));
        let some = IntStream::range(0, 9).take_while(|x| Ok(x < 5));
        Ok([
            listed(&sum.boxed())?,
            listed(
                &IntStream::range(0, 3)
                    .flat_map(|x| Ok(IntStream::range(0, x)))
                    .boxed(),
            )?,
            listed(&IntStream::of([3, 1, 3, 2]).distinct().sorted().boxed())?,
            listed(&some.drop_while(|x| Ok(x < 3)).boxed())?,
            listed(&of([1, 2]).map_to_double(|x| Ok(x as f64 / 2.0)).boxed())?,
            listed(
                &of([1, 2])
                    .map_to_long(|x| Ok(x as i64 * 10_000_000_000))
                    .boxed(),
            )?,
            listed(&of([1, 2]).as_double_stream().boxed())?,
            listed(&of([1, 2]).map_to_obj(|x| Ok(named(&x))))?,
            text(&of([5, 6]).none_match(|x| Ok(x > 5))?),
            text(&of([5, 6]).any_match(|x| Ok(x > 5))?),
            text(&of([5, 6]).all_match(|x| Ok(x > 5))?),
            call(|| of([1, 1]).limit(-2).map(|_| String::new())),
            call(|| of([1, 1]).skip(-2).map(|_| String::new())),
        ]
        .concat())
    }),
    ("operations of long and double", || {
        let longs = |x: [i64; 2]| LongStream::of(x);
        let doubles = |x: [f64; 2]| DoubleStream::of(x);
        let sorted = LongStream::of([3, 1, 3])
            .distinct()
            .sorted()
            .map(|x| Ok(x + 1));
        let part = LongStream::range(0, 9).skip(2)?.limit(3)?;
        let more = doubles([2.5, 1.5]).sorted().map(|x| Ok(x * 2.0));
        Ok([
            listed(&sorted.filter(|x| Ok(x > 2)).boxed())?,
            listed(&longs([1 << 33, 5]).map_to_int(|x| Ok(x as i32)).boxed())?,
            listed(&longs([1, 2]).map_to_double(|x| Ok(x as f64 / 4.0)).boxed())?,
            listed(&LongStream::of([1]).as_double_stream().boxed())?,
            listed(&longs([1, 2]).map_to_obj(|x| Ok(named(&x))))?,
            listed(&part.take_while(|x| Ok(x < 4)).boxed())?,
            text(&longs([1, 2]).reduce_all(|a, b| Ok(a - b))?),
            rs(&arrays::to_string(&longs([1, 2]).to_array()?)),
            text(&LongStream::of([1]).any_match(|x| Ok(x == 1))?),
            listed(&more.filter(|x| Ok(x > 3.0)).boxed())?,
            listed(
                &doubles([2.5, -1.5])
                    .map_to_int(|x| Ok(jvm::to_int(x)))
                    .boxed(),
            )?,
            listed(
                &doubles([2.5, -1.5])
                    .map_to_long(|x| Ok(jvm::to_long(x)))
                    .boxed(),
            )?,
            listed(&DoubleStream::of([1.0]).map_to_obj(|x| Ok(named(&x))))?,
            text(&DoubleStream::of([1.0, 2.0, 3.0]).skip(1)?.limit(1)?.sum()?),
            text(&doubles([1.0, 2.0]).reduce(10.0, |a, b| Ok(a / b))?),
            text(&doubles([1.0, 2.0]).reduce_all(|a, b| Ok(a - b))?),
            rs(&arrays::to_string(&doubles([1.0, 2.0]).to_array()?)),
            text(&doubles([1.0, 2.0]).count()?),
            text(&DoubleStream::of([1.0]).all_match(|x| Ok(x > 1.0))?),
            text(&DoubleStream::of([1.0]).none_match(|x| Ok(x > 1.0))?),
        ]
        .concat())
    }),
    ("distinct after asDoubleStream", || {
        let from = 1 << 53;
        let l = || LongStream::range_closed(from, from + 4);
        let twice = || LongStream::of([from + 1, 7, from]).distinct();
        let i = || IntStream::range(0, 3);
        Ok([
            text(&l().as_double_stream().distinct().count()?),
            listed(&l().as_double_stream().distinct().boxed())?,
            listed(&twice().as_double_stream().distinct().boxed())?,
            text(&twice().as_double_stream().boxed().distinct().count()?),
            text(&l().boxed().distinct().count()?),
            listed(&i().as_double_stream().distinct().boxed())?,
            listed(&i().as_long_stream().distinct().boxed())?,
        ]
        .concat())
    }),
    ("forEach of numbers", || {
        IntStream::of([1, 2]).for_each(noted("i"))?;
        LongStream::of([1, 2]).for_each(noted("l"))?;
        DoubleStream::of([1.0, 2.0]).for_each(noted("d"))?;
        Ok(String::new())
    }),
];

// ----------------------------------------------------- random programs

pub(super) fn below(r: &mut Rng, n: i32) -> i32 {
    r.below(n as u64) as i32
}

fn start(r: &mut Rng, most: i32) -> Things<Thing> {
    let (kind, n) = (below(r, SOURCES + 6), below(r, most) + 1);
    let numbers: Vec<i32> = (0..n).map(|_| below(r, 40)).collect();
    let l = things(numbers.clone());
    match kind - SOURCES {
        0 => arrays::stream(&l.to_array()),
        1 => {
            let next = |x: Thing| Ok(thing((*note("g", x).0 * 7 + 3) % 40));
            Stream::iterate(l.at(0), next).limit(n as i64).unwrap()
        }
        2 => Stream::iterate_while(
            l.at(0),
            |x| Ok(*note("h", x).0 < 30),
            |x| Ok(thing(*note("g", x).0 + 4)),
        ),
        3 => {
            let a = start(r, 3);
            Stream::concat(&a, &start(r, 3))
        }
        4 => IntStream::range(numbers[0], numbers[0] + n).map_to_obj(|x| Ok(thing(x))),
        5 => l.stream().filter(|x| Ok(*note("f", x).0 % 5 != 0)),
        _ => (source(kind, &l).stream)(),
    }
}

fn then(r: &mut Rng, s: Things<Thing>, depth: i32) -> Things<Thing> {
    let op = below(r, if depth > 0 { 18 } else { 16 });
    let (k, m) = (below(r, 5) as i64, below(r, 4) + 1);
    match op {
        0 => s.map(move |x| Ok(thing(*note("m", x).0 * m % 40))),
        1 => s.map(|x| Ok(note("m", x))),
        2 | 3 => s.filter(move |x| Ok(*note("f", x).0 % (m + 1) != 0)),
        4 => s.peek(noted("p")),
        5 => s.sorted(),
        6 => s.sorted_by(&by_digit()),
        7 => s.distinct(),
        8 => s.limit(k).unwrap(),
        9 => s.skip(k).unwrap(),
        10 => s.take_while(move |x| Ok(*note("t", x).0 % (m + 3) != 0)),
        11 => s.drop_while(move |x| Ok(*note("d", x).0 % (m + 1) != 0)),
        12 => {
            let ints = s.map_to_int(|x| Ok(*note("i", x).0));
            let ints = ints.filter(move |x| Ok(x % (m + 1) != 0)).distinct();
            ints.map_to_obj(|x| Ok(thing(x)))
        }
        13 => {
            let longs = s.map_to_long(|x| Ok(*note("i", x).0 as i64)).sorted();
            let doubles = longs.as_double_stream();
            doubles.map_to_obj(|x| Ok(thing(jvm::to_int(x))))
        }
        14 => s.flat_map(|x| {
            Ok(match *note("l", x.clone()).0 % 3 {
                0 => Stream::empty(),
                _ => Stream::of([x.clone(), thing(*x.0 / 2)]),
            })
        }),
        15 => {
            let boxed = s.map_to_int(|x| Ok(*x.0)).boxed();
            boxed.map(|x| Ok(thing(x)))
        }
        16 => {
            let parts: Vec<Things<Thing>> = (0..8)
                .map(|_| {
                    let s = start(r, 3);
                    then(r, s, depth - 1)
                })
                .collect();
            let mut parts = parts.into_iter();
            s.flat_map(move |x| Ok(parts.next().unwrap_or_else(|| Stream::of([x]))))
        }
        _ => {
            let other = start(r, 3);
            let other = then(r, other, depth - 1);
            match m > 2 {
                true => Stream::concat(&s, &other),
                false => Stream::concat(&other, &s),
            }
        }
    }
}

fn pipe_run(r: &mut Rng, d: &mut Digest) {
    LOG.take();
    let mut s = start(r, 8);
    for _ in 0..below(r, 5) {
        s = then(r, s, 2);
    }
    let (end, k) = (below(r, 16), below(r, 5) + 2);
    let had = LOG.take();
    let is_k = move |x: Thing| Ok(*note("a", x).0 % k == 0);
    let add = |a: Thing, b: Thing| Ok(thing((*note("r", a).0 + *b.0) % 40));
    let got = logged(|| {
        Ok(match end {
            0 | 1 => text(&s.to_list()?),
            2 => rs(&arrays::to_string(&s.to_array()?)),
            3 => text(&s.count()?),
            4 => {
                s.for_each(noted("e"))?;
                String::new()
            }
            5 => text(&s.any_match(is_k)?),
            6 => text(&s.all_match(|x| Ok(!is_k(x)?))?),
            7 => text(&s.none_match(is_k)?),
            8 => text(&s.find_first()?),
            9 => text(&s.max(&by_digit())?),
            10 => text(&s.min(&Comparator::natural_order())?),
            11 => text(&s.reduce_all(add)?),
            12 => text(&s.reduce(thing(k), add)?),
            13 => text(&s.map_to_int(|x| Ok(*note("i", x).0)).sum()?),
            14 => text(&s.map_to_double(|x| Ok(*x.0 as f64 / 8.0)).average()?),
            _ => {
                let it = s.iterator();
                while it.has_next() {
                    note("n", it.next()?);
                }
                String::new()
            }
        })
    });
    d.add(&format!("{end}{got}{}", had.trim()));
}

/// A step that throws at some of its calls, as a result or without one.
fn breaking(r: &mut Rng, s: Things<Thing>) -> Things<Thing> {
    let again = below(r, 9) + 2;
    let mut left = below(r, 6);
    let mut step = move |x: Thing| {
        left -= 1;
        if left >= 0 {
            return Ok(x);
        }
        left = again;
        refuse(*x.0, *x.0).map(|_| x)
    };
    match below(r, 2) {
        0 => s.map(step),
        _ => s.peek(move |x| {
            step(x).or_throw();
            Ok(())
        }),
    }
}

fn again_run(r: &mut Rng, d: &mut Digest) {
    LOG.take();
    let mut s = start(r, 8);
    for _ in 0..below(r, 4) + 1 {
        s = then(r, s, 1);
        s = breaking(r, s);
    }
    let it = s.iterator();
    let had = LOG.take();
    let got = logged(|| {
        let next = || match it.has_next() {
            true => Ok(text(&it.next()?)),
            false => Ok("end".to_owned()),
        };
        Ok((0..24).map(|_| call(next) + " ").collect())
    });
    d.add(&format!("{got}{}", had.trim()));
}

pub(super) fn some_double(r: &mut Rng) -> f64 {
    match below(r, 8) {
        0 => {
            let all = [
                0.0,
                -0.0,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NAN,
                f64::MAX,
                f64::from_bits(1),
                1e100,
                -1e100,
            ];
            all[below(r, 9) as usize]
        }
        1 | 2 => f64::from_bits(r.next()),
        3 => below(r, 2000) as f64 / 100.0 - 10.0,
        4 => below(r, 100) as f64 * 1e15,
        _ => (r.next() as i64 >> 12) as f64 / 1e9,
    }
}

fn number_run(r: &mut Rng, d: &mut Digest) {
    let (kind, n, k) = (below(r, 3), below(r, 12), below(r, 5) + 1);
    let (mut x, mut l, mut i) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..n {
        x.push(some_double(r));
        let longs = [
            below(r, 20) as i64,
            r.next() as i64,
            r.next() as i64 >> 40,
            i64::MAX,
            i64::MIN,
        ];
        let long = longs[below(r, 5) as usize];
        l.push(long);
        i.push(match below(r, 2) {
            0 => below(r, 20),
            _ => long as i32,
        });
    }
    let (x, l, i) = (Array::from(x), Array::from(l), Array::from(i));
    let x = || arrays::double_stream(&x);
    let l = || arrays::long_stream(&l);
    let i = || arrays::int_stream(&i);
    let got = call(|| {
        Ok(match kind {
            0 => [
                text(&x().sum()?),
                text(&x().average()?),
                text(&x().max()?),
                text(&x().min()?),
                listed(&x().sorted().boxed())?,
                text(&x().distinct().count()?),
                text(&x().skip(k as i64)?.limit(3)?.sum()?),
                call(|| Ok(text(&x().summary_statistics()?))),
            ]
            .concat(),
            1 => [
                text(&l().sum()?),
                text(&l().average()?),
                text(&l().max()?),
                text(&l().min()?),
                listed(&l().sorted().boxed())?,
                text(&l().distinct().count()?),
                text(&l().as_double_stream().sum()?),
                text(&l().summary_statistics()?),
            ]
            .concat(),
            _ => [
                text(&i().sum()?),
                text(&i().average()?),
                text(&i().max()?),
                text(&i().min()?),
                listed(&i().sorted().boxed())?,
                text(&i().distinct().count()?),
                text(&i().as_double_stream().sum()?),
                text(&i().summary_statistics()?),
                listed(&i().filter(move |y| Ok(y % k == 0)).boxed())?,
            ]
            .concat(),
        })
    });
    d.add(&format!("{kind}{got}"));
}

#[test]
fn random_streams_match_the_jdk() {
    sweep(PIPE_SWEEP, pipe_run);
}

#[test]
fn random_streams_that_go_on_after_exceptions_match_the_jdk() {
    sweep(AGAIN_SWEEP, again_run);
}

#[test]
fn random_numbers_match_the_jdk() {
    sweep(NUMBERS_SWEEP, number_run);
}
