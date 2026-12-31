//! Maps that cannot be changed: `Map.of` and those of `Collections`.

use std::rc::Rc;

use super::collection::add_none;
use super::entry::{Pair, SetValue};
use super::exceptions::{null_pointer, unsupported_operation};
use super::fixed_list::Fixed;
use super::fixed_set::{
    Probed, empty_set, fixed_iterator, null_called, read_only_iterator, singleton,
};
use super::map::{Change, Each, MapOps, Refusal, View, Views, When};
use super::stream_sources::Start;
use super::sub_map::{Bound, SortedOps};
use super::{Collection, Comparator, Entry, Iterator, Map, Object, Set, Throwable, TreeMap, views};

struct FixedMap<K, V> {
    made_by: Fixed,
    entries: Probed<K, V>,
}

/// `Map.of(entries)`.
pub(super) fn map_of<K: Object, V: Object>(entries: Vec<(K, V)>) -> Map<K, V> {
    map_of_all(entries, false)
}

/// The same for entries whose order may change from run to run.
pub(super) fn map_of_all<K: Object, V: Object>(entries: Vec<(K, V)>, varies: bool) -> Map<K, V> {
    let check = |(key, value): &(K, V)| {
        if key.is_null() || value.is_null() {
            null_pointer();
        }
    };
    if entries.len() == 1 {
        check(&entries[0]);
        return map(Fixed::Of, Probed::few(entries));
    }
    let mut table = Probed::for_entries(entries.len(), varies);
    for entry in entries {
        check(&entry);
        table.add_new(entry.0, entry.1, "duplicate key: ");
    }
    map(Fixed::Of, table)
}

fn map<K: Object, V: Object>(made_by: Fixed, entries: Probed<K, V>) -> Map<K, V> {
    Map(Rc::new(FixedMap { made_by, entries }))
}

/// `Map.copyOf(map)`: the same map when it is one of `Map.of`.
pub(super) fn map_copy_of<K: Object, V: Object>(map: &Map<K, V>) -> Map<K, V> {
    if map
        .0
        .class_name()
        .starts_with("java.util.ImmutableCollections$Map")
    {
        return map.clone();
    }
    if map.is_empty() {
        return map_of_all(Vec::new(), false);
    }
    // `toArray` asks for the size.
    map.size();
    let pairs = map.any_order().map(|pair| (pair.key(), pair.value()));
    map_of_all(pairs.collect(), map.0.varies())
}

/// `Map.entry(key, value)`.
pub(super) fn entry<K: Object, V: Object>(key: K, value: V) -> Entry<K, V> {
    if key.is_null() || value.is_null() {
        null_pointer();
    }
    Entry::over(Pair::new(key, value), SetValue::ThrowsNotSupported)
}

/// `Collections.emptyMap()`.
pub(super) fn empty_map<K: Object, V: Object>() -> Map<K, V> {
    map(Fixed::Empty, Probed::few([]))
}

/// `Collections.singletonMap(key, value)`.
pub(super) fn singleton_map<K: Object, V: Object>(key: K, value: V) -> Map<K, V> {
    map(Fixed::Single, Probed::few([(key, value)]))
}

impl<K: Object, V: Object> FixedMap<K, V> {
    /// Throws for a `null` in a map of `Map.of`, with the message of a map
    /// of one entry, or of more.
    fn check_null(&self, is_null: bool, more: Option<(&str, &str)>) {
        if self.made_by != Fixed::Of || !is_null {
            return;
        }
        match (self.entries.len(), more) {
            (1, _) => null_called("equals(Object)", "o"),
            (2.., Some((call, name))) => null_called(call, name),
            _ => null_pointer(),
        }
    }
}

impl<K: Object, V: Object> MapOps<K, V> for FixedMap<K, V> {
    fn class_name(&self) -> &'static str {
        match self.made_by {
            Fixed::Empty => "java.util.Collections$EmptyMap",
            Fixed::Single => "java.util.Collections$SingletonMap",
            _ if self.entries.len() == 1 => "java.util.ImmutableCollections$Map1",
            _ => "java.util.ImmutableCollections$MapN",
        }
    }

    /// The empty map asks only whether the other is empty.
    fn own_equals(&self, other: &Map<K, V>) -> Option<bool> {
        (self.made_by == Fixed::Empty).then(|| other.is_empty())
    }

    fn view_class(&self, view: View) -> &'static str {
        match view {
            View::Keys => "java.util.AbstractMap$1",
            View::Values => "java.util.AbstractMap$2",
            View::Entries => "java.util.ImmutableCollections$MapN$1",
        }
    }

    fn size(&self) -> i32 {
        self.entries.len() as i32
    }

    fn find(&self, key: &K) -> Option<Rc<Pair<K, V>>> {
        self.check_null(key.is_null(), None);
        if self.entries.len() < 2 {
            let only = self.entries.pairs().next().cloned();
            return only.filter(|pair| key.equals(&pair.key()));
        }
        self.entries.find(key).cloned()
    }

    fn walk(self: Rc<Self>) -> Iterator<Rc<Pair<K, V>>> {
        if self.varies() {
            super::unsupported("the order of this Map.of, which changes from run to run,");
        }
        fixed_iterator(self.entries.pairs().cloned().collect(), self.made_by)
    }

    /// By the entries: here `null` is no error.
    fn contains_entry(&self, entry: &Entry<K, V>) -> bool {
        let pairs = self.entries.pairs().cloned();
        let mut entries = pairs.map(|pair| Entry::over(pair, SetValue::Throws));
        entries.any(|other| entry.equals(&other))
    }

    fn get(&self, key: &K) -> Option<V> {
        self.check_null(key.is_null(), Some(("hashCode()", "pk")));
        self.find(key).map(|pair| pair.value())
    }

    fn get_or_default(&self, key: &K, value: V) -> V {
        self.get(key).unwrap_or(value)
    }

    fn contains_value(self: Rc<Self>, value: &V) -> bool {
        self.check_null(value.is_null(), None);
        let mut pairs = self.entries.pairs();
        pairs.any(|pair| value.equals(&pair.value()))
    }

    fn put(&self, _key: K, _value: V) -> Option<V> {
        unsupported_operation()
    }

    fn put_if_absent(&self, _key: K, _value: V) -> Option<V> {
        unsupported_operation()
    }

    fn put_all(&self, other: &Map<K, V>) {
        if self.made_by == Fixed::Of {
            unsupported_operation();
        }
        add_none(&other.entry_set().into());
    }

    fn replace(&self, _key: K, _value: V) -> Option<V> {
        unsupported_operation()
    }

    fn remove(&self, key: &K) -> Option<V> {
        if self.made_by == Fixed::Of || self.find(key).is_some() {
            unsupported_operation();
        }
        None
    }

    fn alter(
        &self,
        _key: K,
        _when: When,
        _change: &mut Change<'_, V>,
    ) -> Result<Option<V>, Throwable> {
        unsupported_operation()
    }

    fn clear(self: Rc<Self>) {
        if self.made_by != Fixed::Empty {
            unsupported_operation();
        }
    }

    fn replace_all(self: Rc<Self>, _change: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        if self.made_by != Fixed::Empty {
            unsupported_operation();
        }
        Ok(())
    }

    fn varies(&self) -> bool {
        self.entries.len() > 1
    }

    fn in_any_order(self: Rc<Self>) -> Vec<Rc<Pair<K, V>>> {
        self.entries.pairs().cloned().collect()
    }

    fn set_value(&self) -> SetValue {
        match self.made_by {
            Fixed::Of => SetValue::ThrowsNotSupported,
            _ => SetValue::Throws,
        }
    }

    fn refusal(&self) -> Option<Refusal> {
        Some(Refusal::Found)
    }

    fn own_views(self: Rc<Self>) -> Option<Views<K, V>> {
        let pair = || self.entries.pairs().next().cloned();
        let entry = |pair| Entry::over(pair, self.set_value());
        Some(match self.made_by {
            Fixed::Empty => (empty_set(), empty_set().into(), empty_set()),
            Fixed::Single => {
                let pair = pair()?;
                let (key, value) = (singleton(pair.key()), singleton(pair.value()));
                (key, value.into(), singleton(entry(pair)))
            }
            _ if self.entries.len() == 1 => {
                let (keys, values) = (views::keys(self.clone()), views::values(self.clone()));
                (Set(keys), Collection(values), Set::of([entry(pair()?)]))
            }
            _ => return None,
        })
    }

    fn is_shared(&self) -> bool {
        self.entries.len() == 0
    }
}

// ------------------------------------------- views that cannot change it

const MAP: &str = "java.util.Collections$UnmodifiableMap";
const SORTED_MAP: &str = "java.util.Collections$UnmodifiableSortedMap";

/// `Collections.unmodifiableMap(map)`: itself when it is one already.
pub(super) fn read_only_map<K: Object, V: Object>(map: &Map<K, V>) -> Map<K, V> {
    if map.0.class_name() == MAP {
        return map.clone();
    }
    Map(Rc::new(ReadOnly {
        of: map.0.clone(),
        map: map.clone(),
        class: MAP,
    }))
}

/// `Collections.unmodifiableSortedMap(map)`: itself when it is one already.
pub(super) fn read_only_sorted_map<K: Object, V: Object>(map: &TreeMap<K, V>) -> TreeMap<K, V> {
    if map.0.class_name() == SORTED_MAP {
        return map.clone();
    }
    TreeMap::over(read_only_sorted(map.ops().clone()))
}

fn read_only_sorted<K: Object, V: Object>(of: Rc<dyn SortedOps<K, V>>) -> Rc<dyn SortedOps<K, V>> {
    let map = Map(of.clone());
    let class = SORTED_MAP;
    Rc::new(ReadOnly { of, map, class })
}

/// A view of a map, or of one that is sorted.
struct ReadOnly<K: Object, V: Object, M: ?Sized> {
    of: Rc<M>,
    /// The same map.
    map: Map<K, V>,
    class: &'static str,
}

impl<K: Object, V: Object, M: MapOps<K, V> + ?Sized> MapOps<K, V> for ReadOnly<K, V, M> {
    fn class_name(&self) -> &'static str {
        self.class
    }

    fn view_class(&self, view: View) -> &'static str {
        match view {
            View::Keys => "java.util.Collections$UnmodifiableSet",
            View::Values => "java.util.Collections$UnmodifiableCollection",
            View::Entries => "java.util.Collections$UnmodifiableMap$UnmodifiableEntrySet",
        }
    }

    fn size(&self) -> i32 {
        self.of.size()
    }

    fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    fn viewed(&self) -> Option<Map<K, V>> {
        Some(self.map.clone())
    }

    fn contains_entry(&self, entry: &Entry<K, V>) -> bool {
        self.of.contains_entry(entry)
    }

    fn find(&self, key: &K) -> Option<Rc<Pair<K, V>>> {
        self.of.find(key)
    }

    fn walk(self: Rc<Self>) -> Iterator<Rc<Pair<K, V>>> {
        read_only_iterator(self.of.clone().walk())
    }

    fn get(&self, key: &K) -> Option<V> {
        self.of.get(key)
    }

    fn get_or_default(&self, key: &K, value: V) -> V {
        self.of.get_or_default(key, value)
    }

    fn contains_value(self: Rc<Self>, value: &V) -> bool {
        self.of.clone().contains_value(value)
    }

    fn put(&self, _key: K, _value: V) -> Option<V> {
        unsupported_operation()
    }

    fn put_if_absent(&self, _key: K, _value: V) -> Option<V> {
        unsupported_operation()
    }

    fn put_all(&self, _other: &Map<K, V>) {
        unsupported_operation()
    }

    fn replace(&self, _key: K, _value: V) -> Option<V> {
        unsupported_operation()
    }

    fn remove(&self, _key: &K) -> Option<V> {
        unsupported_operation()
    }

    fn alter(
        &self,
        _key: K,
        _when: When,
        _change: &mut Change<'_, V>,
    ) -> Result<Option<V>, Throwable> {
        unsupported_operation()
    }

    fn clear(self: Rc<Self>) {
        unsupported_operation()
    }

    fn for_each(self: Rc<Self>, action: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        self.of.clone().for_each(action)
    }

    fn replace_all(self: Rc<Self>, _change: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        unsupported_operation()
    }

    fn source(self: Rc<Self>, view: View) -> Start<Rc<Pair<K, V>>> {
        self.of.clone().source(view)
    }

    fn each_of_view(self: Rc<Self>, action: &mut Each<'_, K, V>) -> Result<(), Throwable> {
        self.of.clone().each_of_view(action)
    }

    fn order(&self) -> Option<Option<Comparator<K>>> {
        self.of.order().filter(|_| self.class == SORTED_MAP)
    }

    fn varies(&self) -> bool {
        self.of.varies()
    }

    fn in_any_order(self: Rc<Self>) -> Vec<Rc<Pair<K, V>>> {
        self.of.clone().in_any_order()
    }

    fn set_value(&self) -> SetValue {
        SetValue::ThrowsInView
    }

    fn refusal(&self) -> Option<Refusal> {
        Some(Refusal::Always)
    }
}

impl<K: Object, V: Object> SortedOps<K, V> for ReadOnly<K, V, dyn SortedOps<K, V>> {
    fn end_entry(&self, side: usize) -> Option<Rc<Pair<K, V>>> {
        self.of.end_entry(side)
    }

    fn near_entry(&self, key: &K, side: usize, inclusive: bool) -> Option<Rc<Pair<K, V>>> {
        self.of.near_entry(key, side, inclusive)
    }

    fn poll(&self, _side: usize) -> Option<Rc<Pair<K, V>>> {
        unsupported_operation()
    }

    fn part(
        self: Rc<Self>,
        from: Bound<K>,
        to: Bound<K>,
    ) -> Result<Rc<dyn SortedOps<K, V>>, Throwable> {
        let part = self.of.clone().part(from, to)?;
        Ok(read_only_sorted(part))
    }

    fn turned(self: Rc<Self>) -> Rc<dyn SortedOps<K, V>> {
        read_only_sorted(self.of.clone().turned())
    }
}
