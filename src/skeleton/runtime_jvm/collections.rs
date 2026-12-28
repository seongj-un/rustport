//! `java.util.Collections`.

use super::{
    Collection, Comparator, List, Map, Object, OrThrow, Random, Set, Throwable, ToCollection,
};
use super::{TreeMap, TreeSet};

/// `Collections.sort(list)`: in natural order, stable.
pub fn sort<T: Object>(list: &List<T>) {
    list.sort_natural();
}

/// `Collections.sort(list, by)`: stable, as [`List::sort`].
pub fn sort_with<T: Object>(list: &List<T>, by: &Comparator<T>) {
    list.sort(by);
}

/// `Collections.reverse(list)`.
pub fn reverse<T: Object>(_list: &List<T>) {
    todo!()
}

/// `Collections.swap(list, i, j)`.
pub fn swap<T: Object>(_list: &List<T>, _i: i32, _j: i32) -> Result<(), Throwable> {
    todo!()
}

/// `Collections.fill(list, x)`: every place that is there.
pub fn fill<T: Object>(_list: &List<T>, _x: T) {
    todo!()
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
    elements
        .into_iter()
        .fold(false, |changed, x| c.add(x) | changed)
}

/// `Collections.binarySearch(list, x)` in a sorted list: where `x` is, or
/// `-(where it belongs) - 1`.
pub fn binary_search<T: Object>(list: &List<T>, x: &T) -> i32 {
    binary_search_with(list, x, &Comparator::natural_order())
}

/// `Collections.binarySearch(list, x, by)`.
pub fn binary_search_with<T: Object>(_list: &List<T>, _x: &T, _by: &Comparator<T>) -> i32 {
    todo!()
}

/// `Collections.max(c)`: the first of the greatest; `NoSuchElementException`
/// for an empty collection.
pub fn max<T: Object>(c: &impl ToCollection<T>) -> Result<T, Throwable> {
    max_with(c, &Comparator::natural_order())
}

/// `Collections.max(c, by)`.
pub fn max_with<T: Object>(_c: &impl ToCollection<T>, _by: &Comparator<T>) -> Result<T, Throwable> {
    todo!()
}

/// `Collections.min(c)`: the first of the least; `NoSuchElementException`
/// for an empty collection.
pub fn min<T: Object>(c: &impl ToCollection<T>) -> Result<T, Throwable> {
    min_with(c, &Comparator::natural_order())
}

/// `Collections.min(c, by)`.
pub fn min_with<T: Object>(_c: &impl ToCollection<T>, _by: &Comparator<T>) -> Result<T, Throwable> {
    todo!()
}

/// `Collections.frequency(c, x)`.
pub fn frequency<T: Object>(_c: &impl ToCollection<T>, _x: &T) -> i32 {
    todo!()
}

/// `Collections.disjoint(a, b)`: whether they have no element in common.
pub fn disjoint<T: Object>(_a: &impl ToCollection<T>, _b: &impl ToCollection<T>) -> bool {
    todo!()
}

/// `Collections.unmodifiableList(list)`: a view that cannot change it.
pub fn unmodifiable_list<T: Object>(_list: &List<T>) -> List<T> {
    todo!()
}

/// `Collections.unmodifiableSet(set)`: a view that cannot change it.
pub fn unmodifiable_set<T: Object>(_set: &Set<T>) -> Set<T> {
    todo!()
}

/// `Collections.unmodifiableCollection(c)`: a view that cannot change it.
pub fn unmodifiable_collection<T: Object>(_c: &impl ToCollection<T>) -> Collection<T> {
    todo!()
}

/// `Collections.unmodifiableMap(map)`: a view that cannot change it.
pub fn unmodifiable_map<K: Object, V: Object>(_map: &Map<K, V>) -> Map<K, V> {
    todo!()
}

/// `Collections.unmodifiableSortedSet(set)`: a view that cannot change it.
pub fn unmodifiable_sorted_set<T: Object>(_set: &TreeSet<T>) -> TreeSet<T> {
    todo!()
}

/// `Collections.unmodifiableSortedMap(map)`: a view that cannot change it.
pub fn unmodifiable_sorted_map<K: Object, V: Object>(_map: &TreeMap<K, V>) -> TreeMap<K, V> {
    todo!()
}

/// `Collections.emptyList()`: it cannot be changed.
pub fn empty_list<T: Object>() -> List<T> {
    todo!()
}

/// `Collections.emptySet()`: it cannot be changed.
pub fn empty_set<T: Object>() -> Set<T> {
    todo!()
}

/// `Collections.emptyMap()`: it cannot be changed.
pub fn empty_map<K: Object, V: Object>() -> Map<K, V> {
    todo!()
}

/// `Collections.singletonList(x)`: it cannot be changed.
pub fn singleton_list<T: Object>(_x: T) -> List<T> {
    todo!()
}

/// `Collections.singleton(x)`: a set that cannot be changed.
pub fn singleton<T: Object>(_x: T) -> Set<T> {
    todo!()
}

/// `Collections.singletonMap(key, value)`: it cannot be changed.
pub fn singleton_map<K: Object, V: Object>(_key: K, _value: V) -> Map<K, V> {
    todo!()
}

/// `Collections.nCopies(n, x)`: a list that cannot be changed.
pub fn n_copies<T: Object>(_n: i32, _x: T) -> Result<List<T>, Throwable> {
    todo!()
}
