//! The collectors of the JVM runtime against JDK 25: the programs of
//! `JvmCollectors.java`, and what they gave there
//! (`expected_collectors.rs`). The elements and the log are those of
//! `tests_streams.rs`.

use super::collections::sweep;
use super::streams::{
    End, Got, Program, Thing, Things, below, by_digit, call, logged, note, nums, run_all,
    some_double, stops, text, thing, things,
};
use super::{Cases, Digest, Rng, jvm, rs};
use jvm::collectors::*;
use jvm::{
    ArrayDeque, ArrayList, Collector, Comparator, Entry, Enum, EnumMap, HashMap, IntStream,
    JString, LinkedHashMap, LinkedHashSet, LinkedList, List, Map, Object, Set, Stream, Throwable,
    TreeMap, TreeSet, collections,
};

include!("expected_collectors.rs");

type By<T, R> = Collector<'static, T, R>;

fn shown(x: &impl Object) -> String {
    format!("{} {}", text(x), x.class_name())
}

fn worded(x: impl Object) -> Result<JString, Throwable> {
    Ok(x.to_jstring())
}

fn number(x: Thing) -> Result<i32, Throwable> {
    Ok(*x.0)
}

// --------------------------------------- one collector, four streams

fn key(x: Thing) -> Result<Thing, Throwable> {
    Ok(note("k", thing(*x.0 % 16)))
}

/// A collector that says what it is given.
fn told() -> By<Thing, JString> {
    let list = mapping(|x| Ok(note("d", x)), &to_list());
    collecting_and_then(&list, |l: List<Thing>| Ok(note("z", l.to_jstring())))
}

fn value(x: Thing) -> Result<Thing, Throwable> {
    Ok(note("v", x))
}

fn word(x: Thing) -> Result<JString, Throwable> {
    Ok(note("v", x.to_jstring()))
}

fn join(a: JString, b: JString) -> Result<JString, Throwable> {
    Ok(note("j", a.concat(b)))
}

fn halves(x: Thing) -> Result<bool, Throwable> {
    Ok(*note("p", x).0 % 2 == 0)
}

type One = (&'static str, fn(Things<Thing>) -> Got);

const ONE: &[One] = &[
    ("toList", |s| Ok(shown(&s.collect(&to_list())?))),
    ("toSet", |s| Ok(shown(&s.collect(&to_set())?))),
    ("toUnmodifiableList", |s| {
        Ok(shown(&s.collect(&to_unmodifiable_list())?))
    }),
    ("toUnmodifiableSet", |s| {
        let set = s.map(number).collect(&to_unmodifiable_set())?;
        Ok(text(&set.stream().sorted().to_list()?))
    }),
    ("toUnmodifiableMap", |s| {
        let map = to_unmodifiable_map(Ok, |x| Ok(x + 1));
        let map = s.map(number).distinct().collect(&map)?;
        Ok(text(&map.key_set().stream().sorted().to_list()?))
    }),
    ("toCollection of a TreeSet", |s| {
        let set = to_collection(|| Ok(note("n", TreeSet::new())));
        Ok(shown(&s.collect(&set)?))
    }),
    ("toCollection of a LinkedList", |s| {
        Ok(shown(&s.collect(&to_collection(|| Ok(LinkedList::new())))?))
    }),
    ("toCollection of an ArrayDeque", |s| {
        Ok(shown(&s.collect(&to_collection(|| Ok(ArrayDeque::new())))?))
    }),
    ("toMap", |s| Ok(shown(&s.collect(&to_map(key, value))?))),
    ("toMap of distinct ones", |s| {
        let map = to_map(|x| Ok(thing(x)), Ok);
        Ok(shown(&s.map(number).distinct().collect(&map)?))
    }),
    ("toMap and merge", |s| {
        Ok(shown(&s.collect(&to_map_merging(key, word, join))?))
    }),
    ("toMap in a TreeMap", |s| {
        let map = to_map_in(key, word, join, || Ok(note("n", TreeMap::new())));
        Ok(shown(&s.collect(&map)?))
    }),
    ("toMap in a LinkedHashMap", |s| {
        let map = to_map_in(key, word, |_, b| Ok(b), || Ok(LinkedHashMap::new()));
        Ok(shown(&s.collect(&map)?))
    }),
    ("groupingBy", |s| Ok(shown(&s.collect(&grouping_by(key))?))),
    ("groupingBy and counting", |s| {
        Ok(shown(&s.collect(&grouping_by_with(key, &counting()))?))
    }),
    ("groupingBy and told", |s| {
        Ok(shown(&s.collect(&grouping_by_with(key, &told()))?))
    }),
    ("groupingBy in a TreeMap", |s| {
        let map = grouping_by_in(key, || Ok(note("n", TreeMap::new())), &told());
        Ok(shown(&s.collect(&map)?))
    }),
    ("groupingBy in a TreeMap by digits", |s| {
        let make = || Ok(TreeMap::with_comparator(&by_digit()));
        Ok(shown(&s.collect(&grouping_by_in(key, make, &told()))?))
    }),
    ("groupingBy in a LinkedHashMap", |s| {
        let map = grouping_by_in(key, || Ok(LinkedHashMap::new()), &told());
        Ok(shown(&s.collect(&map)?))
    }),
    ("groupingBy in the order of use", |s| {
        let make = || LinkedHashMap::with_access_order(16, 0.75, true);
        Ok(shown(&s.collect(&grouping_by_in(key, make, &told()))?))
    }),
    ("groupingBy twice", |s| {
        let inner = grouping_by_in(|x: Thing| Ok(*x.0 % 2), || Ok(TreeMap::new()), &told());
        let outer = grouping_by_with(|x: Thing| Ok(*x.0 % 3), &inner);
        Ok(shown(&s.collect(&outer)?))
    }),
    ("partitioningBy", |s| {
        Ok(shown(&s.collect(&partitioning_by(halves))?))
    }),
    ("partitioningBy and told", |s| {
        Ok(shown(&s.collect(&partitioning_by_with(halves, &told()))?))
    }),
    ("joining", |s| {
        Ok(rs(&s.map(worded).collect(&joining(""))?))
    }),
    ("joining with a text", |s| {
        Ok(rs(&s.map(worded).collect(&joining(", "))?))
    }),
    ("joining between texts", |s| {
        let between = joining_between(", ", "[", ")");
        Ok(rs(&s.map(worded).collect(&between)?))
    }),
    ("counting", |s| Ok(text(&s.collect(&counting())?))),
    ("summing", |s| {
        let sum = summing_int(|x: i32| Ok(note("i", x).wrapping_mul(100_000_000)));
        Ok(text(&s.map(number).collect(&sum)?))
    }),
    ("summing longs", |s| {
        let sum = summing_long(|x| Ok(note("i", x) as i64 * 100_000_000));
        Ok(text(&s.map(number).collect(&sum)?))
    }),
    ("summing doubles", |s| {
        let sum = summing_double(|x| Ok(note("i", x) as f64 / 10.0));
        Ok(text(&s.map(number).collect(&sum)?))
    }),
    ("averaging", |s| {
        let mean = averaging_int(|x| Ok(note("i", x)));
        Ok(text(&s.map(number).collect(&mean)?))
    }),
    ("averaging longs", |s| {
        let mean = averaging_long(|x| Ok(note("i", x) as i64 * 1_000_000_007));
        Ok(text(&s.map(number).collect(&mean)?))
    }),
    ("averaging doubles", |s| {
        let mean = averaging_double(|x| Ok(note("i", x) as f64 / 10.0));
        Ok(text(&s.map(number).collect(&mean)?))
    }),
    ("mapping", |s| {
        let list = mapping(|x: Thing| Ok(note("m", *x.0 + 1)), &to_list());
        Ok(text(&s.collect(&list)?))
    }),
    ("filtering", |s| {
        let some = filtering(|x| Ok(*note("f", x).0 > 2), &told());
        Ok(text(&s.collect(&some)?))
    }),
    ("flatMapping", |s| {
        let more = |x: Thing| {
            let both = Stream::of([note("l", x.clone()), thing(5)]);
            let both = both.peek(|y| {
                note("i", y);
                Ok(())
            });
            both.limit(*x.0 as i64 % 3)
        };
        Ok(text(&s.collect(&flat_mapping(more, &told()))?))
    }),
    ("flatMapping to nothing", |s| {
        let some = |x: Thing| {
            Ok(match *x.0 > 2 {
                true => Stream::empty(),
                false => Stream::of([x]),
            })
        };
        Ok(text(&s.collect(&flat_mapping(some, &to_list()))?))
    }),
    ("reducing", |s| {
        let op = |a, b| Ok(note("r", a * 3 % 1000 + b));
        Ok(text(&s.map(number).collect(&reducing(7, op))?))
    }),
    ("reducing without a first", |s| {
        let op = |a, b| Ok(note("r", a * 3 % 1000 + b));
        Ok(text(&s.map(number).collect(&reducing_all(op))?))
    }),
    ("minBy", |s| Ok(text(&s.collect(&min_by(&by_digit()))?))),
    ("maxBy", |s| Ok(text(&s.collect(&max_by(&by_digit()))?))),
    ("minBy in natural order", |s| {
        Ok(text(&s.collect(&min_by(&Comparator::natural_order()))?))
    }),
    ("collectingAndThen", |s| {
        let size = collecting_and_then(&to_list(), |l: List<Thing>| Ok(note("z", l.size())));
        Ok(text(&s.collect(&size)?))
    }),
    ("after sorted", |s| {
        let s = s.sorted_by(&by_digit()).peek(|x| {
            note("p", x);
            Ok(())
        });
        let list = to_collection(|| Ok(note("n", ArrayList::new())));
        Ok(text(&s.collect(&list)?))
    }),
    ("after limit", |s| {
        let s = s.peek(|x| {
            note("p", x);
            Ok(())
        });
        Ok(text(&s.limit(2)?.collect(&told())?))
    }),
];

#[test]
fn each_collector_matches_the_jdk() {
    let mut c = Cases::of(COLLECT_CASES);
    let lists: [&[i32]; 4] = [
        &[3, 1, 2, 1],
        &[],
        &[33, 17, 1, 49, 20],
        &[120, 121, 130, 120, 7],
    ];
    for (name, body) in ONE {
        c.case(name, || {
            let one = |l: &[i32]| logged(|| body(things(l.iter().copied()).stream())) + " ";
            lists.map(one).concat()
        });
    }
    c.report();
}

// ------------------------------------------------------ named programs

#[derive(Clone, Copy)]
enum Small {
    One,
    Two,
}

impl Enum for Small {
    const CLASS: &'static str = "JvmCollectors$Small";

    fn values() -> Vec<Small> {
        vec![Small::One, Small::Two]
    }

    fn ordinal(&self) -> i32 {
        *self as i32
    }

    fn name(&self) -> &'static str {
        ["ONE", "TWO"][*self as usize]
    }
}

fn refused<T: Object, R: Object>(by: &By<T, R>, l: &List<T>) -> String {
    call(|| Ok(text(&l.stream().collect(by)?)))
}

type E = Option<i32>;

/// A list where a 0 stands for `null`.
fn given(numbers: impl IntoIterator<Item = i32>) -> List<E> {
    let l = ArrayList::new();
    for x in numbers {
        l.add((x != 0).then_some(x));
    }
    l
}

fn one<T>(_: T) -> Result<i32, Throwable> {
    Ok(1)
}

fn sum(a: i32, b: i32) -> Result<i32, Throwable> {
    Ok(a.wrapping_add(b))
}

fn half(x: E) -> Result<i32, Throwable> {
    Ok(x.unwrap() % 2)
}

/// Java's `(a, b) -> null`.
fn none<T, U>(_: T, _: T) -> Result<Option<U>, Throwable> {
    Ok(None)
}

fn refusals_of_null(c: i32) -> Got {
    let nulls = || Comparator::nulls_first(&Comparator::<i32>::natural_order());
    let words = || {
        let l = ArrayList::new();
        for x in [Some("a"), None, Some("b")] {
            l.add(x.map(JString::from));
        }
        l
    };
    let tree = || Ok(TreeMap::<E, i32>::new());
    Ok(match c {
        0 => [
            refused(&to_map(Ok, one), &given([1, 0, 2])),
            refused(&grouping_by(Ok), &given([1, 0])),
            refused(&to_map_merging(Ok, one, sum), &given([0, 1, 0])),
            refused(&to_map_in(Ok, one, |a, _| Ok(a), tree), &given([0, 1])),
            refused(&to_unmodifiable_map(Ok, one), &given([0, 1])),
            refused(
                &grouping_by_in(Ok, || Ok(TreeMap::<E, i64>::new()), &counting()),
                &given([1, 0]),
            ),
            refused(&to_map(Ok, one), &given([0, 0])),
        ]
        .concat(),
        1 => [
            refused(&to_map(one, Ok), &given([1, 0, 2])),
            refused(&to_map(Ok, Ok), &given([0])),
            refused(
                &to_map_merging(one, Ok, |a: E, b: E| Ok(Some(a.unwrap() + b.unwrap()))),
                &given([1, 0]),
            ),
            refused(&to_unmodifiable_map(one, Ok), &given([0])),
            refused(&to_map_merging(half, Ok, none::<E, i32>), &given([1, 2, 3])),
            refused(
                &to_map_in(half, Ok, none::<E, i32>, || Ok(LinkedHashMap::new())),
                &given([1, 2, 3, 5]),
            ),
        ]
        .concat(),
        2 => [
            refused(&to_list(), &given([1, 0])),
            refused(&to_set(), &given([1, 0, 0])),
            refused(&to_unmodifiable_list(), &given([1, 0])),
            refused(&to_unmodifiable_set(), &given([1, 0])),
            refused(&counting(), &given([1, 0])),
            refused(&joining(","), &words()),
            refused(&joining(""), &words()),
            refused(&min_by(&nulls()), &given([1, 0])),
            refused(&max_by(&nulls()), &given([0])),
            refused(&reducing_all(|_, _| Ok(None)), &given([1, 2])),
            refused(&reducing_all(|_, _| Ok(None)), &given([1, 2, 3])),
            refused(&reducing(None, |_, b| Ok(b)), &given([])),
            refused(&to_collection(|| Ok(TreeSet::new())), &given([1, 0])),
            refused(&partitioning_by(|x: E| Ok(x.is_none())), &given([1, 0, 2])),
        ]
        .concat(),
        _ => [
            refused(
                &grouping_by_with(half, &reducing(None, |_, _| Ok(None))),
                &given([1, 2, 3]),
            ),
            refused(
                &grouping_by_in(
                    half,
                    || Ok(TreeMap::new()),
                    &reducing(None, |_, _| Ok(None)),
                ),
                &given([1, 2, 3]),
            ),
            refused(
                &partitioning_by_with(|x: E| Ok(x > Some(2)), &reducing(None, |a, _| Ok(a))),
                &given([1, 2, 3]),
            ),
        ]
        .concat(),
    })
}

fn a_partition() -> Got {
    let by = partitioning_by(|x| Ok(x > 2));
    let m = nums(5).stream().collect(&by)?;
    let none = Stream::<i32>::empty().collect(&by)?;
    let empty = List::of([]);
    let copy = HashMap::from(&m);
    let mut b = [
        text(&m),
        text(&none),
        text(&m.size()),
        text(&m.is_empty()),
        text(&m.get(&true)),
        text(&m.get(&false)),
        text(&m.contains_key(&true)),
        text(&m.contains_value(&List::of([3, 4]))),
        text(&m.key_set()),
        text(&m.values()),
        text(&m.entry_set()),
        shown(&m),
        shown(&m.key_set()),
        shown(&m.values()),
        shown(&m.entry_set()),
        text(&m.get_or_default(&true, empty.clone())),
        text(&m.hash_code()),
        text(&m.equals(&copy)),
        text(&copy.equals(&m)),
        text(&m.equals(&none)),
        text(&TreeMap::from(&m)),
        text(&copy),
    ]
    .concat();
    let done = |change: &dyn Fn()| {
        change();
        Ok(String::new())
    };
    let sizes = || {
        m.entry_set().stream().map(|e: Entry<bool, List<i32>>| {
            Ok(JString::from(format!(
                "{}={}",
                e.get_key(),
                e.get_value().size()
            )))
        })
    };
    let calls: [&dyn Fn() -> Got; 20] = [
        &|| Ok(text(&m.put(true, empty.clone()))),
        &|| Ok(text(&m.remove(&true))),
        &|| Ok(text(&m.put_if_absent(true, empty.clone()))),
        &|| Ok(text(&m.compute_if_absent(true, |_| Ok(empty.clone()))?)),
        &|| {
            let empty = |_, _| Ok(Some(empty.clone()));
            Ok(text(&m.compute_if_present(true, empty)?))
        },
        &|| Ok(text(&m.merge(true, empty.clone(), |x, _| Ok(x))?)),
        &|| done(&|| m.clear()),
        &|| {
            m.replace_all(|_, v| Ok(note("a", v)))
                .map(|()| String::new())
        },
        &|| Ok(text(&m.replace(true, empty.clone()))),
        &|| Ok(text(&m.key_set().remove(&true))),
        &|| Ok(text(&m.key_set().remove_if(Ok)?)),
        &|| Ok(text(&m.values().remove(&empty))),
        &|| Ok(text(&m.values().remove(&List::of([3, 4])))),
        &|| done(&|| m.put_all(&Map::of([]))),
        &|| done(&|| m.put_all(&none)),
        &|| {
            let first = m.entry_set().iterator().next()?;
            Ok(text(&first.set_value(empty.clone())))
        },
        &|| {
            let it = m.key_set().iterator();
            it.next()?;
            it.remove().map(|()| String::new())
        },
        &|| Ok(text(&sizes().to_list()?)),
        &|| Ok(text(&m.key_set().stream().filter(Ok).count()?)),
        &|| {
            let sizes = m.values().stream().map_to_int(|l| Ok(l.size()));
            Ok(text(&sizes.sum()?))
        },
    ];
    for one in calls {
        b += &call(one);
    }
    m.for_each(|k, v: List<i32>| {
        note("e", JString::from(format!("{k}{}", text(&v))));
        Ok(())
    })?;
    m.get(&true).unwrap().add(9);
    Ok(b + &text(&m))
}

/// Which of two values that are equal is asked.
fn what_a_partition_asks() -> Got {
    let first = collecting_and_then(&to_list(), |l: List<Thing>| l.get(0));
    let by = partitioning_by_with(|x: Thing| Ok(*x.0 > 3), &first);
    let m = things([3, 4]).stream().collect(&by)?;
    let (four, other, five) = (m.get(&true).unwrap(), thing(4), thing(5));
    let (copy, unlike) = (HashMap::from(&m), HashMap::from(&m));
    unlike.put(true, five.clone());
    let entry = |key: bool, value: &Thing| Map::entry(key, value.clone());
    let calls: [&dyn Fn() -> bool; 14] = [
        &|| m.contains_value(&five),
        &|| m.contains_value(&four),
        &|| m.values().contains(&other),
        &|| m.entry_set().contains(&entry(true, &five)),
        &|| m.entry_set().contains(&entry(true, &four)),
        &|| m.entry_set().contains(&entry(false, &five)),
        &|| m.entry_set().remove(&entry(true, &five)),
        &|| m.entry_set().remove(&entry(true, &other)),
        &|| m.values().remove(&five),
        &|| m.values().remove(&other),
        &|| m.equals(&copy),
        &|| copy.equals(&m),
        &|| m.equals(&unlike),
        &|| unlike.equals(&m),
    ];
    let told = calls.map(|one| note("|", JString::from(call(|| Ok(text(&one()))))));
    Ok(told.map(|one| text(&one)).concat())
}

fn words() -> Got {
    let words = JString::from("the quick brown fox jumps over the lazy dog and the cat Aa BB C#");
    let words = List::of(&words.split(" "));
    let length = |w: JString| Ok(w.length());
    let s = || words.stream();
    let upper = mapping(|w: JString| Ok(w.to_upper_case()), &joining("|"));
    let size = collecting_and_then(&to_list(), |l: List<JString>| Ok(l.size()));
    let last = max_by(&Comparator::<JString>::natural_order());
    Ok([
        text(&s().collect(&grouping_by_with(Ok, &counting()))?),
        text(&s().collect(&grouping_by_in(length, || Ok(TreeMap::new()), &upper))?),
        text(&s().collect(&to_map_merging(|w: JString| w.char_at(0), one, sum))?),
        text(&s().collect(&partitioning_by_with(
            |w: JString| Ok(w.length() > 3),
            &counting(),
        ))?),
        text(&s().collect(&to_set())?),
        text(&s().collect(&grouping_by(|w: JString| Ok(w.length() % 2 == 0)))?),
        text(&s().collect(&grouping_by_with(length, &size))?),
        text(&s().collect(&grouping_by_with(length, &averaging_int(length)))?),
        text(&s().collect(&grouping_by_with(length, &last))?),
    ]
    .concat())
}

fn many_keys() -> Got {
    let mut b = String::new();
    for by in [1, 7, 16, 1024] {
        let l = IntStream::range(0, 40)
            .map_to_obj(move |x| Ok(x * by))
            .to_list()?;
        let counted = || l.stream().collect(&grouping_by_with(Ok, &counting()));
        b += &text(&counted()?);
        b += &text(&l.stream().collect(&to_map(Ok, one))?);
        b += &text(&l.stream().collect(&to_map_merging(Ok, one, |x, _| Ok(x)))?);
        b += &text(&l.stream().collect(&to_set())?);
        let wide = grouping_by_in(Ok, || HashMap::with_capacity(100), &counting());
        b += &text(&l.stream().collect(&wide)?);
        let m = counted()?;
        for i in 50..90 {
            m.put(i * by, 0);
        }
        for i in 0..30 {
            m.remove(&(i * by));
        }
        b += &text(&m);
    }
    Ok(b)
}

fn sets_without_an_order() -> Got {
    let s = || Set::of([1, 2, 3, 4]).stream();
    let e = || {
        let map = Map::of([("a", 1), ("b", 2), ("c", 3)].map(|(k, v)| (JString::from(k), v)));
        map.entry_set().stream()
    };
    type Of = Entry<JString, i32>;
    let (k, v) = (|x: Of| Ok(x.get_key()), |x: Of| Ok(x.get_value()));
    let odd = |x: i32| Ok(x % 2);
    let first = |a: i32, _: i32| Ok(a);
    let natural = Comparator::<i32>::natural_order;
    let two = |x: i32| Ok(Stream::of([x, x + 3]));
    let size = collecting_and_then(&to_set(), |s: Set<i32>| Ok(s.size()));
    let sets = to_collection(|| Ok(TreeSet::new()));
    let fixed = s().collect(&to_unmodifiable_set())?;
    let by_key = Entry::<JString, i32>::comparing_by_key();
    let swapped = e().collect(&to_unmodifiable_map(v, k))?;
    Ok([
        text(&s().collect(&to_set())?),
        text(&s().collect(&counting())?),
        text(&s().collect(&summing_int(Ok))?),
        text(&s().collect(&summing_long(|x| Ok(x as i64)))?),
        text(&s().collect(&averaging_int(Ok))?),
        text(&s().collect(&averaging_long(|x| Ok(x as i64)))?),
        text(&s().collect(&to_map(Ok, |x| Ok(x * x)))?),
        text(&s().collect(&grouping_by_with(odd, &counting()))?),
        text(&s().collect(&grouping_by_in(odd, || Ok(TreeMap::new()), &to_set()))?),
        text(&s().collect(&partitioning_by_with(|x| Ok(x > 3), &counting()))?),
        text(&s().collect(&sets)?),
        text(&s().collect(&min_by(&natural()))?),
        text(&s().collect(&max_by(&natural()))?),
        text(&fixed.stream().sorted().to_list()?),
        text(&s().collect(&mapping(odd, &to_set()))?),
        text(&s().collect(&filtering(|x| Ok(x > 2), &counting()))?),
        text(&s().collect(&flat_mapping(two, &to_set()))?),
        text(&s().collect(&size)?),
        text(&s().sorted().collect(&to_list())?),
        text(&e().collect(&to_map_in(k, v, first, || Ok(TreeMap::new())))?),
        text(
            &e().sorted_by(&by_key).collect(&to_map_in(
                k,
                v,
                first,
                || Ok(LinkedHashMap::new()),
            ))?,
        ),
        text(&e().map(k).sorted().collect(&joining(","))?),
        text(&swapped.get(&2)),
    ]
    .concat())
}

const PROGRAMS: &[Program] = &[
    ("a used stream", || {
        let s = nums(3).stream();
        s.count()?;
        let list = to_collection(|| Ok(note("n", ArrayList::new())));
        Ok(text(&s.collect(&list)?))
    }),
    ("a collector used twice", || {
        let c = grouping_by_with(|x: Thing| Ok(*x.0 % 2), &told());
        let of = |l: &[i32]| Ok(text(&things(l.iter().copied()).stream().collect(&c)?));
        Ok(of(&[1, 2, 3])? + &of(&[4, 5])? + &of(&[])?)
    }),
    ("an exception of a key", || {
        let map = grouping_by(|x| jvm::div(6, note("k", x) - 1));
        Ok(text(&nums(3).stream().collect(&map)?))
    }),
    ("an exception of a value", || {
        let map = to_map(|x| Ok(note("k", x)), |x| jvm::div(6, note("v", x) - 1));
        Ok(text(&nums(3).stream().collect(&map)?))
    }),
    ("an exception of a finisher", || {
        let down = |l: List<i32>| jvm::div(6, note("z", l).size() - 1);
        let down = collecting_and_then(&to_list(), down);
        let map = grouping_by_with(|x| Ok(x % 3), &down);
        Ok(text(&nums(5).stream().collect(&map)?))
    }),
    ("an exception of make", || {
        let make = || {
            note("n", 1);
            let e = Throwable::new("java.lang.IllegalStateException", "no");
            Err::<List<i32>, _>(e)
        };
        let s = nums(3).stream().peek(|x| {
            note("", x);
            Ok(())
        });
        Ok(text(&s.collect(&to_collection(make))?))
    }),
    ("keys that are null", || refusals_of_null(0)),
    ("values that are null", || refusals_of_null(1)),
    ("elements that are null", || refusals_of_null(2)),
    ("results that are null", || refusals_of_null(3)),
    ("a key that comes twice", || {
        let word = |x: i32| Ok(JString::from(format!("v{x}")));
        let odd = |x: i32| Ok(x % 2);
        let l = List::of([1, 2, 3, 5]);
        let list = to_map(|_| Ok(JString::from("k")), |x| Ok(List::of([x])));
        Ok(refused(&to_map(odd, word), &l)
            + &refused(&to_unmodifiable_map(odd, word), &l)
            + &refused(&list, &List::of([1, 2])))
    }),
    ("a partition", a_partition),
    ("what a partition asks", what_a_partition_asks),
    ("a map that is given", || {
        let m = TreeMap::with_comparator(&Comparator::reverse_order());
        let given = m.clone();
        let count = grouping_by_in(|x| Ok(x % 3), move || Ok(given.clone()), &counting());
        let r = nums(7).stream().collect(&count)?;
        let t = HashMap::from(&Map::of([(1, 5)]));
        let given = t.clone();
        let tens = |a, b| Ok(a * 10 + b);
        let map = to_map_in(Ok, Ok, tens, move || Ok(given.clone()));
        let u = nums(3).stream().collect(&map)?;
        let l = nums(2);
        let given = l.clone();
        let list = to_collection(move || Ok(given.clone()));
        let k = nums(3).stream().collect(&list)?;
        let same = [r.same(&m), u.same(&t), k.same(&l)].map(|x| x.to_string());
        Ok([
            text(&m),
            same[0].clone(),
            text(&t),
            same[1].clone(),
            text(&l),
            same[2].clone(),
        ]
        .concat())
    }),
    ("a map that cannot be changed", || {
        let first = |a: i32, _: i32| Ok(a);
        let view = || Ok(collections::unmodifiable_map(&HashMap::new()));
        let fixed = || Ok(Map::of([]));
        let list = || Ok(List::of([]));
        let (some, none) = (List::of([1]), List::of([]));
        Ok([
            refused(&to_map_in(Ok, Ok, first, view), &some),
            refused(&to_map_in(Ok, Ok, first, fixed), &some),
            refused(&to_map_in(Ok, Ok, first, fixed), &none),
            refused(&to_collection(list), &some),
            refused(&to_collection(list), &none),
        ]
        .concat())
    }),
    ("an EnumMap", || {
        let s = || Stream::of([Small::Two, Small::One, Small::Two]);
        let count = grouping_by_in(Ok, || Ok(EnumMap::new()), &counting());
        let map = to_map_in(Ok, one, sum, || Ok(EnumMap::new()));
        Ok(shown(&s().collect(&count)?) + &shown(&s().collect(&map)?))
    }),
    ("what can be changed", || {
        let l = nums(2).stream().collect(&to_list())?;
        l.add(5);
        let s = nums(2).stream().collect(&to_set())?;
        s.add(5);
        let m = nums(4).stream().collect(&grouping_by(|x| Ok(x % 2)))?;
        m.get(&1).unwrap().add(9);
        m.put(7, List::of([]));
        let fixed = nums(2).stream().collect(&to_unmodifiable_list())?;
        let one = nums(1).stream().collect(&to_unmodifiable_set())?;
        let map = nums(1).stream().collect(&to_unmodifiable_map(Ok, Ok))?;
        let none = Stream::<i32>::empty();
        Ok([
            text(&l),
            text(&s),
            text(&m),
            call(|| Ok(text(&fixed.add(1)))),
            call(|| Ok(text(&one.add(1)))),
            call(|| Ok(text(&map.put(1, 1)))),
            shown(&fixed),
            shown(&one),
            shown(&map),
            shown(&nums(3).stream().collect(&to_unmodifiable_list())?),
            shown(&none.collect(&to_unmodifiable_set())?),
        ]
        .concat())
    }),
    ("sums that wrap", || {
        let s = || Stream::of([i32::MAX, 1]);
        Ok([
            text(&s().collect(&summing_int(Ok))?),
            text(&s().collect(&summing_long(|x| Ok(x as i64)))?),
            text(&s().collect(&averaging_int(Ok))?),
            text(&s().collect(&summing_long(|_| Ok(i64::MAX)))?),
            text(&s().collect(&averaging_long(|_| Ok(i64::MAX)))?),
            text(&s().collect(&averaging_double(|x| Ok(x as f64)))?),
        ]
        .concat())
    }),
    ("sums of doubles", || {
        let infinite = f64::INFINITY;
        let mut b = String::new();
        for l in [
            &[0.1, 0.2, 0.3][..],
            &[1.0, 1e100, 1.0, -1e100],
            &[-0.0],
            &[infinite, 1.0],
            &[infinite, -infinite],
            &[1e308, 1e308, -1e308],
            &[f64::NAN, 1.0],
            &[],
        ] {
            let s = || Stream::of(l.iter().copied());
            b += &(text(&s().collect(&summing_double(Ok))?) + " ");
            b += &(text(&s().collect(&averaging_double(Ok))?) + " ");
        }
        Ok(b)
    }),
    ("words", words),
    ("many keys", many_keys),
    ("sets without an order", sets_without_an_order),
];

#[test]
fn programs_that_collect_match_the_jdk() {
    let mut c = Cases::of(COLLECTOR_CASES);
    run_all(&mut c, PROGRAMS);
    c.report();
}

#[test]
fn what_shows_an_order_stops_where_the_order_varies() {
    fn odd(x: i32) -> Result<i32, Throwable> {
        Ok(x % 2)
    }
    fn first(a: i32, _: i32) -> Result<i32, Throwable> {
        Ok(a)
    }
    fn by_part() -> Comparator<i32> {
        Comparator::comparing_int(odd)
    }
    const NEED_AN_ORDER: &[End<i32>] = &[
        ("toList", |s| Ok(text(&s.collect(&to_list())?))),
        ("toUnmodifiableList", |s| {
            Ok(text(&s.collect(&to_unmodifiable_list())?))
        }),
        ("toCollection of a list", |s| {
            Ok(text(&s.collect(&to_collection(|| Ok(ArrayList::new())))?))
        }),
        ("toCollection in the order they came", |s| {
            let set = to_collection(|| Ok(LinkedHashSet::new()));
            Ok(text(&s.collect(&set)?))
        }),
        ("toCollection by a part", |s| {
            let set = to_collection(|| Ok(TreeSet::with_comparator(&by_part())));
            Ok(text(&s.collect(&set)?))
        }),
        ("toMap in the order they came", |s| {
            let map = to_map_in(Ok, Ok, first, || Ok(LinkedHashMap::new()));
            Ok(text(&s.collect(&map)?))
        }),
        ("toMap by a part", |s| {
            let make = || Ok(TreeMap::with_comparator(&by_part()));
            Ok(text(&s.collect(&to_map_in(Ok, Ok, first, make))?))
        }),
        ("toMap of a part", |s| {
            Ok(text(&s.collect(&to_map(odd, Ok))?))
        }),
        ("toMap of a part and merge", |s| {
            Ok(text(&s.collect(&to_map_merging(odd, Ok, first))?))
        }),
        ("groupingBy", |s| Ok(text(&s.collect(&grouping_by(odd))?))),
        ("groupingBy in the order they came", |s| {
            let map = grouping_by_in(odd, || Ok(LinkedHashMap::new()), &counting());
            Ok(text(&s.collect(&map)?))
        }),
        ("groupingBy by a part", |s| {
            let make = || Ok(TreeMap::with_comparator(&by_part()));
            Ok(text(&s.collect(&grouping_by_in(Ok, make, &counting()))?))
        }),
        ("partitioningBy", |s| {
            Ok(text(&s.collect(&partitioning_by(|x| Ok(x > 2)))?))
        }),
        ("joining", |s| {
            let words = s.map(|x| Ok(x.to_jstring()));
            Ok(text(&words.collect(&joining(""))?))
        }),
        ("reducing", |s| {
            Ok(text(&s.collect(&reducing(0, |a, b| Ok(a - b)))?))
        }),
        ("reducing without a first", |s| {
            Ok(text(&s.collect(&reducing_all(|a, b| Ok(a - b)))?))
        }),
        ("summingDouble", |s| {
            Ok(text(&s.collect(&summing_double(|x| Ok(x as f64)))?))
        }),
        ("averagingDouble", |s| {
            Ok(text(&s.collect(&averaging_double(|x| Ok(x as f64)))?))
        }),
        ("minBy a part", |s| {
            Ok(text(&s.collect(&min_by(&by_part()))?))
        }),
        ("maxBy a part", |s| {
            Ok(text(&s.collect(&max_by(&by_part()))?))
        }),
        ("mapping", |s| {
            Ok(text(&s.collect(&mapping(odd, &to_list()))?))
        }),
        ("filtering", |s| {
            Ok(text(&s.collect(&filtering(|x| Ok(x > 1), &to_list()))?))
        }),
    ];
    let of = || Set::of([1, 2, 3, 4]).stream();
    let keys = || Map::of([(1, 5), (2, 6), (3, 7), (4, 8)]).key_set().stream();
    let some = || of().filter(|x| Ok(x > 0)).map(Ok);
    for source in [&of as &dyn Fn() -> Things<i32>, &keys, &some] {
        for got in stops(source, NEED_AN_ORDER) {
            assert!(got.contains(": the order of "), "{got}");
        }
    }
    // One element is in the same place each time.
    let one = || Set::of([2]).stream();
    for got in stops(&one, NEED_AN_ORDER) {
        assert!(got.contains(": ="), "{got}");
    }
    // In a group of its own too.
    let groups = of().collect(&grouping_by(Ok)).unwrap();
    assert_eq!(text(&groups), "{1=[1], 2=[2], 3=[3], 4=[4]}");
    // A list whose elements give streams without an order.
    let inner: &[End<i32>] = &[
        ("a list", |s| {
            let more = |x| Ok(Set::of([x, x + 10]).stream());
            Ok(text(&s.collect(&flat_mapping(more, &to_list()))?))
        }),
        ("a sum", |s| {
            let more = |x| Ok(Set::of([x, x + 10]).stream());
            Ok(text(&s.collect(&flat_mapping(more, &summing_int(Ok)))?))
        }),
    ];
    let got = stops(&|| Stream::of([1, 2]), inner);
    assert!(got[0].contains("a list: the order of "), "{got:?}");
    assert_eq!(got[1], "a sum: =26");
}

#[test]
fn a_map_that_holds_something_is_not_grouped_into() {
    let into: &[End<i32>] = &[
        ("full", |s| {
            let make = || Ok(HashMap::from(&Map::of([(1, 1)])));
            Ok(text(&s.collect(&grouping_by_in(Ok, make, &counting()))?))
        }),
        ("fixed", |s| {
            let make = || Ok(Map::of([]));
            Ok(text(&s.collect(&grouping_by_in(Ok, make, &counting()))?))
        }),
    ];
    assert_eq!(
        stops(&|| Stream::of([1]), into),
        [
            "full: a groupingBy into a map that has entries",
            "fixed: a groupingBy into a java.util.ImmutableCollections$MapN",
        ]
    );
}

// ----------------------------------------------------- random programs

fn as_text<R: Object>(by: &By<Thing, R>) -> By<Thing, JString> {
    collecting_and_then(by, worded)
}

fn collector(r: &mut Rng, depth: i32) -> By<Thing, JString> {
    let op = below(r, if depth > 0 { 20 } else { 12 });
    let k = below(r, 5) + 1;
    let by = [1, 1, 16, 1024][below(r, 4) as usize];
    let m = below(r, 60) + 1;
    let key = move |x: Thing| Ok(note("k", thing(*x.0 % m * by)));
    let join = move |a: Thing, b: Thing| Ok(note("j", thing((*a.0 + *b.0 * k) % 200)));
    let count = |x: Thing| Ok(*note("i", x).0);
    let mut down = || collector(r, depth - 1);
    match op {
        0 => as_text(&to_list()),
        1 => as_text(&to_set()),
        2 if k > 2 => as_text(&to_collection(|| Ok(TreeSet::with_comparator(&by_digit())))),
        2 => as_text(&to_collection(|| Ok(TreeSet::new()))),
        3 => as_text(&to_map_merging(key, value, join)),
        4 => as_text(&to_map(key, value)),
        5 if k > 2 => as_text(&to_map_in(key, value, join, || Ok(TreeMap::new()))),
        5 => as_text(&to_map_in(key, value, join, || Ok(LinkedHashMap::new()))),
        6 => {
            let between = joining_between(if k > 2 { "," } else { "" }, "<", ">");
            mapping(|x: Thing| Ok(note("m", x.to_jstring())), &between)
        }
        7 => as_text(&counting()),
        8 => as_text(&summing_int(count)),
        9 => as_text(&averaging_int(count)),
        10 if k > 2 => as_text(&min_by(&by_digit())),
        10 => as_text(&max_by(&by_digit())),
        11 => as_text(&reducing(thing(k), join)),
        12 | 13 => as_text(&grouping_by_with(key, &down())),
        14 => {
            let make = move || {
                Ok(match k > 2 {
                    true => TreeMap::with_comparator(&by_digit()),
                    false => TreeMap::new(),
                })
            };
            as_text(&grouping_by_in(key, make, &down()))
        }
        15 => {
            let make = move || LinkedHashMap::with_access_order(16, 0.75, k > 2);
            as_text(&grouping_by_in(key, make, &down()))
        }
        16 => as_text(&partitioning_by_with(
            move |x| Ok(*note("p", x).0 % (k + 1) == 0),
            &down(),
        )),
        17 => filtering(move |x| Ok(*note("f", x).0 % (k + 1) != 0), &down()),
        18 => {
            let more = move |x| {
                if k == 1 {
                    return Ok(Stream::empty());
                }
                let both = Stream::of([note("l", x), thing(k)]);
                Ok(both.filter(move |y| Ok(*y.0 % k != 1)))
            };
            flat_mapping(more, &down())
        }
        _ => collecting_and_then(&down(), |x| Ok(note("z", x))),
    }
}

fn collect_run(r: &mut Rng, d: &mut Digest) {
    let c = collector(r, 2);
    let most = if below(r, 4) == 0 { 120 } else { 12 };
    let numbers: Vec<i32> = (0..below(r, most)).map(|_| below(r, 200)).collect();
    let l = things(numbers);
    let twice = below(r, 5) == 0;
    let got = logged(|| {
        let mut got = rs(&l.stream().collect(&c)?);
        if twice {
            got += &rs(&l.stream().skip(1)?.collect(&c)?);
        }
        Ok(got)
    });
    let x: Vec<f64> = (0..below(r, 6)).map(|_| some_double(r)).collect();
    let x = List::of(x);
    let sums = call(|| {
        let sum = x.stream().collect(&summing_double(Ok))?;
        Ok(text(&sum) + &text(&x.stream().collect(&averaging_double(Ok))?))
    });
    d.add(&(got + &sums));
}

#[test]
fn random_collectors_match_the_jdk() {
    sweep(COLLECT_SWEEP, collect_run);
}
