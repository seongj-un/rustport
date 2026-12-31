//! `java.util.stream.Collectors`: `rows.stream().collect(&collectors::
//! grouping_by_with(|r: Row| Ok(r.city()), &collectors::counting()))?`.
//!
//! A collector that goes into another one is given as `&`. The closures get
//! the elements themselves. Rust does not know the type of such a parameter
//! from the stream: it has to be written.

use std::rc::Rc;

use super::collection::CollectionOps;
use super::collector::{Filling, stop_for_order};
use super::exceptions::{illegal_state_message, null_pointer_message};
use super::fixed_list::Fixed;
use super::map::{By, Came, Groups};
use super::object::is_one;
use super::partition::partition;
use super::pipeline::{Closing, How, Varied};
use super::stages::better;
use super::{
    ArrayList, Collection, Collector, Comparator, DoubleSummaryStatistics, HashMap, HashSet,
    IntSummaryStatistics, Iterator, JString, List, LongSummaryStatistics, Map, Object, Optional,
    Set, Stream, StringBuilder, Throwable, ToCollection, ToMap, fixed_list, fixed_map, fixed_set,
    unsupported,
};

/// The elements that come in an order that changes from run to run. They
/// are kept until all are there: then a collection whose own order does not
/// show it takes them.
struct Later<T> {
    varied: Varied,
    kept: Vec<T>,
}

impl<T> Later<T> {
    fn new(varied: &Varied) -> Later<T> {
        Later {
            varied: varied.clone(),
            kept: Vec::new(),
        }
    }

    /// `x`, when nothing keeps it from being added now. `wait` is called for
    /// the first that has to.
    fn now(&mut self, x: T, wait: impl FnOnce()) -> Option<T> {
        if self.varied.get() {
            if self.kept.is_empty() {
                wait();
            }
            self.kept.push(x);
            return None;
        }
        Some(x)
    }
}

/// What a collection gets of a [`Later`].
struct AnyOrder<T>(Vec<T>);

impl<T: Object> CollectionOps<T> for AnyOrder<T> {
    fn class_name(&self) -> &'static str {
        "java.util.Collection"
    }

    fn size(&self) -> i32 {
        self.0.len() as i32
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        if self.varies() {
            stop_for_order();
        }
        fixed_set::fixed_iterator(self.0.clone(), Fixed::Of)
    }

    fn varies(&self) -> bool {
        self.0.len() > 1
    }

    fn in_any_order(self: Rc<Self>) -> Vec<T> {
        self.0.clone()
    }
}

/// `Collectors.toList()`: an `ArrayList`.
pub fn to_list<'a, T: Object>() -> Collector<'a, T, List<T>> {
    let add = |list: &mut List<T>, x| {
        list.add(x);
        Ok(())
    };
    Collector::in_order(|| Ok(ArrayList::new()), add, Ok)
}

/// `Collectors.toSet()`: a `HashSet`.
pub fn to_set<'a, T: Object>() -> Collector<'a, T, Set<T>> {
    to_collection(|| Ok(HashSet::new()))
}

/// `Collectors.toUnmodifiableList()`: `NullPointerException` for a `null`.
pub fn to_unmodifiable_list<'a, T: Object>() -> Collector<'a, T, List<T>> {
    let add = |all: &mut Vec<T>, x| {
        all.push(x);
        Ok(())
    };
    Collector::in_order(|| Ok(Vec::new()), add, |all| Ok(fixed_list::of(all)))
}

/// `Collectors.toUnmodifiableSet()`: `NullPointerException` for a `null`.
pub fn to_unmodifiable_set<'a, T: Object>() -> Collector<'a, T, Set<T>> {
    collecting_and_then(&to_set(), |set: Set<T>| {
        let varies = set.0.varies();
        Ok(fixed_set::set_of_all(set.0.in_any_order(), varies))
    })
}

/// `Collectors.toCollection(make)`: `to_collection(|| Ok(TreeSet::new()))`.
pub fn to_collection<'a, T: Object, C: ToCollection<T> + 'a>(
    make: impl Fn() -> Result<C, Throwable> + 'a,
) -> Collector<'a, T, C> {
    Collector::new(
        move |varied| {
            let made = make()?;
            let to = made.to_collection();
            Ok((made, to, Later::new(varied)))
        },
        |(_, to, later), x| {
            if let Some(x) = later.now(x, || to.0.wait(true)) {
                to.add(x);
            }
            Ok(())
        },
        |(made, to, later)| {
            if !later.kept.is_empty() {
                to.0.wait(false);
                to.add_all(&Collection(Rc::new(AnyOrder(later.kept))));
            }
            Ok(made)
        },
    )
}

/// `Collectors.toMap(key, value)`: a `HashMap`. `IllegalStateException:
/// Duplicate key 2 (attempted merging values bb and cc)` for a key that
/// comes twice, `NullPointerException` for the value `null`.
pub fn to_map<'a, T: Object, K: Object, V: Object>(
    key: impl Fn(T) -> Result<K, Throwable> + 'a,
    value: impl Fn(T) -> Result<V, Throwable> + 'a,
) -> Collector<'a, T, Map<K, V>> {
    into_map(
        key,
        value,
        || Ok(HashMap::new()),
        By::Put,
        |map, key, value| {
            let Some(there) = map.put_if_absent(key.clone(), value.clone()) else {
                return Ok(());
            };
            let [key, there, value] = [key.to_jstring(), there.to_jstring(), value.to_jstring()];
            let message = JString::new("Duplicate key ").concat(key);
            let message = message.concat(" (attempted merging values ").concat(there);
            let message = message.concat(" and ").concat(value).concat(")");
            Err(illegal_state_message(message))
        },
    )
}

/// `Collectors.toMap(key, value, merge)`: a `HashMap`. `to_map_merging(Ok,
/// |_| Ok(1), |a: i32, b: i32| Ok(a.wrapping_add(b)))`. A `merge` that
/// gives `None` (Java's `null`) removes the key.
pub fn to_map_merging<'a, T: Object, K: Object, V: Object, R: Into<Option<V>>>(
    key: impl Fn(T) -> Result<K, Throwable> + 'a,
    value: impl Fn(T) -> Result<V, Throwable> + 'a,
    merge: impl Fn(V, V) -> Result<R, Throwable> + 'a,
) -> Collector<'a, T, Map<K, V>> {
    to_map_in(key, value, merge, || Ok(HashMap::new()))
}

/// `Collectors.toMap(key, value, merge, make)`: the map is what `make`
/// gives, `|| Ok(TreeMap::new())`.
pub fn to_map_in<'a, T, K, V, R, M>(
    key: impl Fn(T) -> Result<K, Throwable> + 'a,
    value: impl Fn(T) -> Result<V, Throwable> + 'a,
    merge: impl Fn(V, V) -> Result<R, Throwable> + 'a,
    make: impl Fn() -> Result<M, Throwable> + 'a,
) -> Collector<'a, T, M>
where
    T: Object,
    K: Object,
    V: Object,
    R: Into<Option<V>>,
    M: ToMap<K, V> + 'a,
{
    into_map(key, value, make, By::Merge, move |map, key, value| {
        map.merge(key, value, &merge).map(|_| ())
    })
}

/// `Collectors.toUnmodifiableMap(key, value)`.
pub fn to_unmodifiable_map<'a, T: Object, K: Object, V: Object>(
    key: impl Fn(T) -> Result<K, Throwable> + 'a,
    value: impl Fn(T) -> Result<V, Throwable> + 'a,
) -> Collector<'a, T, Map<K, V>> {
    collecting_and_then(&to_map(key, value), |map: Map<K, V>| {
        let pairs = map.any_order().map(|pair| (pair.key(), pair.value()));
        Ok(fixed_map::map_of_all(pairs.collect(), map.0.varies()))
    })
}

/// Puts the entry of each element into the map that `make` gives, with `put`,
/// which is `by`.
fn into_map<'a, T: Object, K: Object, V: Object, M: ToMap<K, V> + 'a>(
    key: impl Fn(T) -> Result<K, Throwable> + 'a,
    value: impl Fn(T) -> Result<V, Throwable> + 'a,
    make: impl Fn() -> Result<M, Throwable> + 'a,
    by: By,
    put: impl Fn(&Map<K, V>, K, V) -> Result<(), Throwable> + 'a,
) -> Collector<'a, T, M> {
    Collector::new(
        move |varied| {
            let made = make()?;
            let to = made.to_map();
            Ok((made, to, Later::new(varied)))
        },
        move |(_, to, later): &mut (M, Map<K, V>, _), x: T| {
            let (key, value) = (key(x.clone())?, value(x)?);
            if value.is_null() {
                to.0.refuse_null(&key);
            }
            match later.now((key, value), || to.0.wait(true)) {
                Some((key, value)) => put(to, key, value),
                None => Ok(()),
            }
        },
        move |(made, to, later)| {
            put_later(&to, later.kept, by);
            Ok(made)
        },
    )
}

/// Puts entries that came in an order that changes from run to run. When a
/// key comes twice, that order shows.
fn put_later<K: Object, V: Object>(map: &Map<K, V>, entries: Vec<(K, V)>, by: By) {
    if entries.is_empty() {
        return;
    }
    map.0.wait(false);
    let size = map.size() + entries.len() as i32;
    if !map.0.put_in_any_order(entries, by) || map.size() != size {
        stop_for_order();
    }
}

/// `Collectors.groupingBy(key)`: a `HashMap` of lists.
pub fn grouping_by<'a, T: Object, K: Object>(
    key: impl Fn(T) -> Result<K, Throwable> + 'a,
) -> Collector<'a, T, Map<K, List<T>>> {
    grouping_by_with(key, &to_list())
}

/// `Collectors.groupingBy(key, down)`: a `HashMap` of what `down` makes of
/// the elements with each key.
pub fn grouping_by_with<'a, T: Object, K: Object, D: Object>(
    key: impl Fn(T) -> Result<K, Throwable> + 'a,
    down: &Collector<'a, T, D>,
) -> Collector<'a, T, Map<K, D>> {
    grouping_by_in(key, || Ok(HashMap::new()), down)
}

/// `Collectors.groupingBy(key, make, down)`: the map is what `make` gives,
/// `|| Ok(TreeMap::new())`, which must be empty.
pub fn grouping_by_in<'a, T: Object, K: Object, D: Object, M: ToMap<K, D> + 'a>(
    key: impl Fn(T) -> Result<K, Throwable> + 'a,
    make: impl Fn() -> Result<M, Throwable> + 'a,
    down: &Collector<'a, T, D>,
) -> Collector<'a, T, M> {
    let down = down.clone();
    Collector::new(
        move |varied| Grouping::new(make()?, varied),
        move |to: &mut Grouping<'a, T, K, D, M>, x: T| to.add(key(x.clone())?, x, &down),
        Grouping::finish,
    )
}

struct Grouping<'a, T, K: Object, D: Object, M> {
    made: M,
    groups: Groups<K, D>,
    /// The first key of each group and what it makes, by its number.
    fillings: Vec<(K, Box<dyn Filling<T, D> + 'a>)>,
    varied: Varied,
    /// Whether an element had a key that was there.
    again: bool,
}

impl<'a, T: Object, K: Object, D: Object, M: ToMap<K, D>> Grouping<'a, T, K, D, M> {
    fn new(made: M, varied: &Varied) -> Result<Grouping<'a, T, K, D, M>, Throwable> {
        let map = made.to_map();
        if !map.is_empty() {
            unsupported("a groupingBy into a map that has entries");
        }
        let Some(groups) = map.0.clone().groups() else {
            unsupported(&["a groupingBy into a ", map.class_name()].concat());
        };
        Ok(Grouping {
            made,
            groups,
            fillings: Vec::new(),
            varied: varied.clone(),
            again: false,
        })
    }

    fn add(&mut self, key: K, x: T, down: &Collector<'a, T, D>) -> Result<(), Throwable> {
        if key.is_null() {
            let message = "element cannot be mapped to a null key";
            return Err(null_pointer_message(message));
        }
        let varying = self.varied.get().then(|| key.clone());
        let fillings = &mut self.fillings;
        let groups = fillings.len();
        let number = self.groups.numbers.compute_if_absent(key, |key| {
            fillings.push((key, down.start(&self.varied)?));
            Ok(fillings.len() as i32 - 1)
        })?;
        let (there, filling) = &mut fillings[number as usize];
        if (number as usize) < groups {
            self.again = true;
            // The first key stays, and the program sees which one it is.
            if varying.is_some_and(|key| !is_one(&key, there)) {
                stop_for_order();
            }
        }
        filling.add(x)
    }

    fn finish(self) -> Result<M, Throwable> {
        let mut fillings: Vec<_> = self.fillings.into_iter().map(Some).collect();
        let mut value = |number: i32| match fillings[number as usize].take() {
            Some((_, filling)) => filling.finish(),
            None => unsupported("a groupingBy that asks for a value twice"),
        };
        let came = match self.varied.get() {
            true => Came::InAnyOrder { again: self.again },
            false => Came::InOrder,
        };
        (self.groups.fill)(came, &mut value)?;
        Ok(self.made)
    }
}

/// `Collectors.partitioningBy(test)`: `{false=[..], true=[..]}`, which
/// cannot be changed.
pub fn partitioning_by<'a, T: Object>(
    test: impl Fn(T) -> Result<bool, Throwable> + 'a,
) -> Collector<'a, T, Map<bool, List<T>>> {
    partitioning_by_with(test, &to_list())
}

/// `Collectors.partitioningBy(test, down)`.
pub fn partitioning_by_with<'a, T: Object, D: Object>(
    test: impl Fn(T) -> Result<bool, Throwable> + 'a,
    down: &Collector<'a, T, D>,
) -> Collector<'a, T, Map<bool, D>> {
    let down = down.clone();
    Collector::new(
        move |varied| Ok((down.start(varied)?, down.start(varied)?)),
        move |(for_true, for_false), x: T| match test(x.clone())? {
            true => for_true.add(x),
            false => for_false.add(x),
        },
        |(for_true, for_false)| Ok(partition(for_true.finish()?, for_false.finish()?)),
    )
}

/// `Collectors.joining(between)`: the texts of the elements. `joining("")`
/// for `Collectors.joining()`.
pub fn joining<'a, T: Object>(between: impl Into<JString>) -> Collector<'a, T, JString> {
    joining_between(between, "", "")
}

/// `Collectors.joining(between, before, after)`.
pub fn joining_between<'a, T: Object>(
    between: impl Into<JString>,
    before: impl Into<JString>,
    after: impl Into<JString>,
) -> Collector<'a, T, JString> {
    let (between, before, after) = (between.into(), before.into(), after.into());
    Collector::in_order(
        || Ok(None),
        move |text: &mut Option<StringBuilder>, x: T| {
            match text {
                Some(text) => _ = text.append(&between).append(&x),
                None => *text = Some(StringBuilder::from_text(x.to_jstring())),
            }
            Ok(())
        },
        move |text| {
            let text = text.unwrap_or_default().to_jstring();
            Ok(before.concat(text).concat(&after))
        },
    )
}

/// `Collectors.counting()`.
pub fn counting<'a, T: Object>() -> Collector<'a, T, i64> {
    let add = |count: &mut i64, _| {
        *count += 1;
        Ok(())
    };
    Collector::new(|_| Ok(0), add, Ok)
}

/// `Collectors.summingInt(number)`: it wraps.
pub fn summing_int<'a, T: Object>(
    number: impl Fn(T) -> Result<i32, Throwable> + 'a,
) -> Collector<'a, T, i32> {
    let add = move |sum: &mut i32, x| {
        *sum = sum.wrapping_add(number(x)?);
        Ok(())
    };
    Collector::new(|_| Ok(0), add, Ok)
}

/// `Collectors.summingLong(number)`: it wraps.
pub fn summing_long<'a, T: Object>(
    number: impl Fn(T) -> Result<i64, Throwable> + 'a,
) -> Collector<'a, T, i64> {
    let add = move |sum: &mut i64, x| {
        *sum = sum.wrapping_add(number(x)?);
        Ok(())
    };
    Collector::new(|_| Ok(0), add, Ok)
}

/// `Collectors.summingDouble(number)`: 0.6 for 0.1, 0.2 and 0.3, as the
/// `sum()` of a `DoubleStream`.
pub fn summing_double<'a, T: Object>(
    number: impl Fn(T) -> Result<f64, Throwable> + 'a,
) -> Collector<'a, T, f64> {
    doubles(number, |all| Ok(all.get_sum()))
}

/// `Collectors.averagingInt(number)`: 0 without elements.
pub fn averaging_int<'a, T: Object>(
    number: impl Fn(T) -> Result<i32, Throwable> + 'a,
) -> Collector<'a, T, f64> {
    let add = move |all: &mut IntSummaryStatistics, x| {
        all.accept(number(x)?);
        Ok(())
    };
    let none = |_: &Varied| Ok(IntSummaryStatistics::default());
    Collector::new(none, add, |all| Ok(all.get_average()))
}

/// `Collectors.averagingLong(number)`: 0 without elements.
pub fn averaging_long<'a, T: Object>(
    number: impl Fn(T) -> Result<i64, Throwable> + 'a,
) -> Collector<'a, T, f64> {
    let add = move |all: &mut LongSummaryStatistics, x| {
        all.accept(number(x)?);
        Ok(())
    };
    let none = |_: &Varied| Ok(LongSummaryStatistics::default());
    Collector::new(none, add, |all| Ok(all.get_average()))
}

/// `Collectors.averagingDouble(number)`: 0 without elements.
pub fn averaging_double<'a, T: Object>(
    number: impl Fn(T) -> Result<f64, Throwable> + 'a,
) -> Collector<'a, T, f64> {
    doubles(number, |all| Ok(all.get_average()))
}

fn doubles<'a, T: Object>(
    number: impl Fn(T) -> Result<f64, Throwable> + 'a,
    finish: fn(DoubleSummaryStatistics) -> Result<f64, Throwable>,
) -> Collector<'a, T, f64> {
    let add = move |all: &mut DoubleSummaryStatistics, x| {
        all.accept(number(x)?);
        Ok(())
    };
    Collector::in_order(|| Ok(DoubleSummaryStatistics::default()), add, finish)
}

/// `Collectors.mapping(change, down)`: `down` gets what `change` makes of
/// the elements.
pub fn mapping<'a, T: Object, U: Object, R: 'a>(
    change: impl Fn(T) -> Result<U, Throwable> + 'a,
    down: &Collector<'a, U, R>,
) -> Collector<'a, T, R> {
    let down = down.clone();
    Collector::new(
        move |varied| down.start(varied),
        move |to, x| to.add(change(x)?),
        |to| to.finish(),
    )
}

/// `Collectors.filtering(test, down)`.
pub fn filtering<'a, T: Object, R: 'a>(
    test: impl Fn(T) -> Result<bool, Throwable> + 'a,
    down: &Collector<'a, T, R>,
) -> Collector<'a, T, R> {
    let down = down.clone();
    Collector::new(
        move |varied| down.start(varied),
        move |to, x: T| match test(x.clone())? {
            true => to.add(x),
            false => Ok(()),
        },
        |to| to.finish(),
    )
}

/// `Collectors.flatMapping(change, down)`: `down` gets the elements of all
/// the streams `change` gives. The order of those is for `down` alone: what
/// this collector is in gets its own elements.
pub fn flat_mapping<'a, T: Object, U: Object, R: 'a>(
    change: impl Fn(T) -> Result<Stream<'a, U>, Throwable> + 'a,
    down: &Collector<'a, U, R>,
) -> Collector<'a, T, R> {
    let down = down.clone();
    Collector::new(
        move |varied| {
            let how = How::in_any_order();
            Ok((down.start(&how.varied)?, how, varied.clone()))
        },
        move |(to, how, varied), x| {
            if varied.get() {
                how.varied.set(true);
            }
            let inner = Closing(change(x)?.0);
            inner.0.each(how, |x| to.add(x))
        },
        |(to, ..)| to.finish(),
    )
}

/// `Collectors.reducing(first, op)`.
pub fn reducing<'a, T: Object>(
    first: T,
    op: impl Fn(T, T) -> Result<T, Throwable> + 'a,
) -> Collector<'a, T, T> {
    let add = move |so_far: &mut T, x| {
        *so_far = op(so_far.clone(), x)?;
        Ok(())
    };
    Collector::in_order(move || Ok(first.clone()), add, Ok)
}

/// `Collectors.reducing(op)`: empty without elements.
pub fn reducing_all<'a, T: Object>(
    op: impl Fn(T, T) -> Result<T, Throwable> + 'a,
) -> Collector<'a, T, Optional<T>> {
    let add = move |so_far: &mut Option<T>, x| {
        *so_far = Some(match so_far.take() {
            Some(so_far) => op(so_far, x)?,
            None => x,
        });
        Ok(())
    };
    Collector::in_order(|| Ok(None), add, |x| Ok(Optional::of_nullable(x)))
}

/// `Collectors.minBy(by)`: the first of the least.
pub fn min_by<'a, T: Object>(by: &Comparator<T>) -> Collector<'a, T, Optional<T>> {
    best_by(by, |order| order <= 0)
}

/// `Collectors.maxBy(by)`: the first of the greatest.
pub fn max_by<'a, T: Object>(by: &Comparator<T>) -> Collector<'a, T, Optional<T>> {
    best_by(by, |order| order >= 0)
}

fn best_by<'a, T: Object>(
    by: &Comparator<T>,
    keeps: fn(i32) -> bool,
) -> Collector<'a, T, Optional<T>> {
    let by = by.clone();
    Collector::new(
        |varied| Ok((None, varied.clone())),
        move |(best, varied): &mut (Option<T>, _), x| {
            *best = Some(match best.take() {
                Some(so_far) => better(&by, keeps, varied, (so_far, x)),
                None => x,
            });
            Ok(())
        },
        |(best, _)| Ok(Optional::of_nullable(best)),
    )
}

/// `Collectors.collectingAndThen(down, change)`: what `change` makes of the
/// result of `down`.
pub fn collecting_and_then<'a, T: Object, D: 'a, R>(
    down: &Collector<'a, T, D>,
    change: impl Fn(D) -> Result<R, Throwable> + 'a,
) -> Collector<'a, T, R> {
    let down = down.clone();
    Collector::new(
        move |varied| down.start(varied),
        |to, x| to.add(x),
        move |to| change(to.finish()?),
    )
}
