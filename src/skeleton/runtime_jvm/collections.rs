//! `java.util.Collections`.

use super::arrays::search;
use super::collection::Sort;
use super::comparator::natural;
use super::exceptions::{illegal_argument, no_such_element};
use super::fixed_list::Fixed;
use super::{Collection, Comparator, List, Map, Object, OrThrow, Random, Set, Throwable};
use super::{ToCollection, TreeMap, TreeSet, fixed_list, fixed_map, fixed_set};

/// `Collections.sort(list)`: in natural order, stable.
pub fn sort<T: Object>(list: &List<T>) {
    list.sort_natural();
}

/// `Collections.sort(list, by)`: stable, as [`List::sort`].
pub fn sort_with<T: Object>(list: &List<T>, by: &Comparator<T>) {
    list.sort(by);
}

/// `Collections.reverse(list)`.
pub fn reverse<T: Object>(list: &List<T>) {
    let size = list.size();
    for i in 0..size / 2 {
        swap(list, i, size - 1 - i).or_throw();
    }
}

/// `Collections.swap(list, i, j)`.
pub fn swap<T: Object>(list: &List<T>, i: i32, j: i32) -> Result<(), Throwable> {
    let x = list.set(j, list.get(i)?)?;
    list.set(i, x)?;
    Ok(())
}

/// `Collections.fill(list, x)`: every place that is there.
pub fn fill<T: Object>(list: &List<T>, x: T) {
    for i in 0..list.size() {
        list.set(i, x.clone()).or_throw();
    }
}

/// `Collections.shuffle(list, random)`.
pub fn shuffle<T: Object>(list: &List<T>, random: &Random) {
    for size in (2..=list.size()).rev() {
        let other = random.next_int_below(size).or_throw();
        swap(list, size - 1, other).or_throw();
    }
}

/// `Collections.addAll(c, a, b)`: `collections::add_all(&c, [a, b])`.
pub fn add_all<T: Object>(c: &impl ToCollection<T>, elements: impl IntoIterator<Item = T>) -> bool {
    let c = c.to_collection();
    let mut changed = false;
    for x in elements {
        changed |= c.add(x);
    }
    changed
}

/// `Collections.binarySearch(list, x)` in a sorted list: where `x` is, or
/// `-(where it belongs) - 1`.
pub fn binary_search<T: Object>(list: &List<T>, x: &T) -> i32 {
    search(list.size(), |i| natural(&list.at(i), x, "\"midVal\""))
}

/// `Collections.binarySearch(list, x, by)`.
pub fn binary_search_with<T: Object>(list: &List<T>, x: &T, by: &Comparator<T>) -> i32 {
    search(list.size(), |i| by.compare(&list.at(i), x))
}

/// `Collections.max(c)`: the first of the greatest; `NoSuchElementException`
/// for an empty collection.
pub fn max<T: Object>(c: &impl ToCollection<T>) -> Result<T, Throwable> {
    best(c, true, |next, best| natural(next, best, "\"next\"") > 0)
}

/// `Collections.max(c, by)`.
pub fn max_with<T: Object>(c: &impl ToCollection<T>, by: &Comparator<T>) -> Result<T, Throwable> {
    best(c, false, |next, best| by.compare(next, best) > 0)
}

/// `Collections.min(c)`: the first of the least; `NoSuchElementException`
/// for an empty collection.
pub fn min<T: Object>(c: &impl ToCollection<T>) -> Result<T, Throwable> {
    best(c, true, |next, best| natural(next, best, "\"next\"") < 0)
}

/// `Collections.min(c, by)`.
pub fn min_with<T: Object>(c: &impl ToCollection<T>, by: &Comparator<T>) -> Result<T, Throwable> {
    best(c, false, |next, best| by.compare(next, best) < 0)
}

/// `by_value` is for the natural order: which of two equal values it is does
/// not show, so the order of the elements does not either.
fn best<T: Object>(
    c: &impl ToCollection<T>,
    by_value: bool,
    better: impl Fn(&T, &T) -> bool,
) -> Result<T, Throwable> {
    let c = c.to_collection();
    if T::PLAIN && by_value && c.0.varies() {
        let elements = c.any_order();
        return elements
            .reduce(|best, x| if better(&x, &best) { x } else { best })
            .ok_or_else(no_such_element);
    }
    let it = c.iterator();
    let mut best = it.next()?;
    while it.has_next() {
        let next = it.next()?;
        if better(&next, &best) {
            best = next;
        }
    }
    Ok(best)
}

/// `Collections.frequency(c, x)`.
pub fn frequency<T: Object>(c: &impl ToCollection<T>, x: &T) -> i32 {
    let c = c.to_collection();
    c.any_order().filter(|y| x.equals(y)).count() as i32
}

/// `Collections.disjoint(a, b)`: whether they have no element in common.
pub fn disjoint<T: Object>(a: &impl ToCollection<T>, b: &impl ToCollection<T>) -> bool {
    let (mut each, mut other) = (a.to_collection(), b.to_collection());
    // The one that is asked is a set, else the longer one.
    let turn = if each.0.sort_of() == Sort::Set {
        true
    } else if other.0.sort_of() == Sort::Set {
        false
    } else {
        let (size, other_size) = (each.size(), other.size());
        if size == 0 || other_size == 0 {
            return true;
        }
        size > other_size
    };
    if turn {
        std::mem::swap(&mut each, &mut other);
    }
    !each.any_order().any(|x| other.contains(&x))
}

/// `Collections.unmodifiableList(list)`: a view that cannot change it.
pub fn unmodifiable_list<T: Object>(list: &List<T>) -> List<T> {
    fixed_list::read_only(list)
}

/// `Collections.unmodifiableSet(set)`: a view that cannot change it.
pub fn unmodifiable_set<T: Object>(set: &Set<T>) -> Set<T> {
    fixed_set::read_only_set(set)
}

/// `Collections.unmodifiableCollection(c)`: a view that cannot change it.
pub fn unmodifiable_collection<T: Object>(c: &impl ToCollection<T>) -> Collection<T> {
    fixed_set::read_only_collection(&c.to_collection())
}

/// `Collections.unmodifiableMap(map)`: a view that cannot change it.
pub fn unmodifiable_map<K: Object, V: Object>(map: &Map<K, V>) -> Map<K, V> {
    fixed_map::read_only_map(map)
}

/// `Collections.unmodifiableSortedSet(set)`: a view that cannot change it.
pub fn unmodifiable_sorted_set<T: Object>(set: &TreeSet<T>) -> TreeSet<T> {
    fixed_set::read_only_sorted_set(set)
}

/// `Collections.unmodifiableSortedMap(map)`: a view that cannot change it.
pub fn unmodifiable_sorted_map<K: Object, V: Object>(map: &TreeMap<K, V>) -> TreeMap<K, V> {
    fixed_map::read_only_sorted_map(map)
}

/// `Collections.emptyList()`: it cannot be changed.
pub fn empty_list<T: Object>() -> List<T> {
    fixed_list::fixed(Fixed::Empty, Vec::new())
}

/// `Collections.emptySet()`: it cannot be changed.
pub fn empty_set<T: Object>() -> Set<T> {
    fixed_set::empty_set()
}

/// `Collections.emptyMap()`: it cannot be changed.
pub fn empty_map<K: Object, V: Object>() -> Map<K, V> {
    fixed_map::empty_map()
}

/// `Collections.singletonList(x)`: it cannot be changed.
pub fn singleton_list<T: Object>(x: T) -> List<T> {
    fixed_list::fixed(Fixed::Single, vec![x])
}

/// `Collections.singleton(x)`: a set that cannot be changed.
pub fn singleton<T: Object>(x: T) -> Set<T> {
    fixed_set::singleton(x)
}

/// `Collections.singletonMap(key, value)`: it cannot be changed.
pub fn singleton_map<K: Object, V: Object>(key: K, value: V) -> Map<K, V> {
    fixed_map::singleton_map(key, value)
}

/// `Collections.nCopies(n, x)`: a list that cannot be changed.
pub fn n_copies<T: Object>(n: i32, x: T) -> Result<List<T>, Throwable> {
    let Ok(length) = usize::try_from(n) else {
        return Err(illegal_argument(format!("List length = {n}")));
    };
    Ok(fixed_list::fixed(Fixed::Copies, vec![x; length]))
}
