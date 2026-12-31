//! The views of a map: `keySet()`, `values()` and `entrySet()`.

use std::rc::Rc;

use super::collection::{Action, CollectionOps, Sort, Test, add_none, remove_one, remove_where};
use super::entry::Pair;
use super::exceptions::unsupported_operation;
use super::map::{MapOps, Refusal, View};
use super::pipeline::{Facts, Source, Step, Varied};
use super::set::{remove_all_of_set, retain_all};
use super::stream_sources::Start;
use super::{
    Collection, Comparator, Entry, Iterate, Iterator, Object, OrThrow, SimpleEntry, Throwable,
};

type AnyMap<K, V> = Rc<dyn MapOps<K, V>>;
/// What a view asks its map.
type Ask<K, V, R> = fn(&AnyMap<K, V>) -> R;
/// Whether the map has an element, or had it before it was removed.
type Has<K, V, T> = fn(&AnyMap<K, V>, &T) -> bool;
/// What a view makes of an entry.
type Make<K, V, T> = fn(&AnyMap<K, V>, Rc<Pair<K, V>>) -> T;

/// A view: the elements `of` makes of the entries of a map.
pub(super) struct MapView<K: Object, V: Object, T: Object> {
    map: AnyMap<K, V>,
    view: View,
    of: Make<K, V, T>,
    in_array: Make<K, V, T>,
    contains: Has<K, V, T>,
    /// Without it an iterator looks for the element.
    remove: Option<Has<K, V, T>>,
    order: Ask<K, V, Option<Option<Comparator<T>>>>,
    /// The view of the map that this one is an unmodifiable view of.
    viewed: Ask<K, V, Option<Collection<T>>>,
    /// The one whose text it has.
    told_by: Ask<K, V, Option<Collection<T>>>,
}

/// `map.keySet()`.
pub(super) fn keys<K: Object, V: Object>(map: AnyMap<K, V>) -> Rc<MapView<K, V, K>> {
    Rc::new(MapView {
        map,
        view: View::Keys,
        of: |_, pair| pair.key(),
        in_array: |_, pair| pair.key(),
        contains: |map, key| map.find(key).is_some(),
        remove: Some(|map, key| map.remove_key(key)),
        order: |map| map.order(),
        viewed: |map| map.viewed().map(|map| map.key_set().into()),
        told_by: |map| map.viewed().map(|map| map.key_set().into()),
    })
}

/// `map.values()`.
pub(super) fn values<K: Object, V: Object>(map: AnyMap<K, V>) -> Rc<MapView<K, V, V>> {
    Rc::new(MapView {
        map,
        view: View::Values,
        of: |_, pair| pair.value(),
        in_array: |_, pair| pair.value(),
        contains: |map, value| map.clone().contains_value(value),
        remove: Some(|map, value| map.clone().remove_value(value)),
        order: |_| None,
        viewed: |_| None,
        told_by: |map| map.viewed().map(|map| map.values()),
    })
}

/// `map.entrySet()`.
pub(super) fn entries<K: Object, V: Object>(map: AnyMap<K, V>) -> Rc<MapView<K, V, Entry<K, V>>> {
    Rc::new(MapView {
        map,
        view: View::Entries,
        of: |map, pair| Entry::over(pair, map.set_value()),
        in_array: |map, pair| match map.copies_entries() {
            true => SimpleEntry::new(pair.key(), pair.value()),
            false => Entry::over(pair, map.set_value()),
        },
        contains: |map, entry| map.contains_entry(entry),
        remove: Some(|map, entry| map.remove_entry(entry)),
        order: |_| None,
        viewed: |_| None,
        told_by: |_| None,
    })
}

impl<K: Object, V: Object, T: Object> CollectionOps<T> for MapView<K, V, T> {
    fn class_name(&self) -> &'static str {
        self.map.view_class(self.view)
    }

    fn sort_of(&self) -> Sort {
        match self.view {
            View::Values => Sort::Other,
            _ => Sort::Set,
        }
    }

    fn order(self: Rc<Self>) -> Option<Option<Comparator<T>>> {
        (self.order)(&self.map)
    }

    fn size(&self) -> i32 {
        self.map.size()
    }

    fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    fn view_of(&self) -> Option<(*const (), View)> {
        let map = match self.map.is_shared() {
            true => self.map.class_name().as_ptr().cast(),
            false => Rc::as_ptr(&self.map).cast(),
        };
        Some((map, self.view))
    }

    fn viewed(&self) -> Option<Collection<T>> {
        (self.viewed)(&self.map)
    }

    fn told_by(&self) -> Option<Collection<T>> {
        (self.told_by)(&self.map)
    }

    fn is_empty_one(&self) -> bool {
        self.view != View::Entries && self.told_by().is_some_and(|of| of.0.is_empty_one())
    }

    fn equals_all(&self) -> bool {
        self.view == View::Keys || self.map.viewed().is_none()
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        Iterator::new(Elements {
            it: self.map.clone().walk(),
            view: self,
        })
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        self.map.size();
        let pairs = self.map.clone().walk().into_iter();
        pairs.map(|pair| (self.in_array)(&self.map, pair)).collect()
    }

    fn varies(&self) -> bool {
        self.map.varies()
    }

    fn in_any_order(self: Rc<Self>) -> Vec<T> {
        let pairs = self.map.clone().in_any_order().into_iter();
        pairs.map(|pair| (self.of)(&self.map, pair)).collect()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        (self.contains)(&self.map, x)
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.check();
        add_none(other)
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        self.check();
        match self.remove {
            Some(remove) if self.map.refusal().is_none() => remove(&self.map, x),
            _ => remove_one(&self.iterator(), x),
        }
    }

    fn remove_if(self: Rc<Self>, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        self.check();
        remove_where(&self.iterator(), test)
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.check();
        if self.view == View::Values {
            return remove_where(&self.iterator(), &mut |x| Ok(other.contains(&x))).or_throw();
        }
        remove_all_of_set(&(self as Rc<dyn CollectionOps<T>>), other)
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.check();
        retain_all(&(self as Rc<dyn CollectionOps<T>>), other)
    }

    fn clear(self: Rc<Self>) {
        let is_fixed = self.map.refusal() == Some(Refusal::Found);
        if is_fixed && self.view == View::Entries && self.map.is_empty() {
            return;
        }
        self.map.clone().clear();
    }

    fn source(self: Rc<Self>) -> Start<T> {
        let (pairs, facts) = self.map.clone().source(self.view);
        let facts = Facts {
            natural: facts.natural && self.view == View::Keys,
            distinct: self.view != View::Values,
            short: false,
        };
        (Box::new(OfPairs { pairs, view: self }), facts)
    }

    fn for_each(self: Rc<Self>, action: &mut Action<'_, T>) -> Result<(), Throwable> {
        let map = self.map.clone();
        map.each_of_view(&mut |pair| action((self.of)(&self.map, pair)))
    }
}

impl<K: Object, V: Object, T: Object> MapView<K, V, T> {
    /// Throws for a view that refuses every change.
    fn check(&self) {
        if self.map.refusal() == Some(Refusal::Always) {
            unsupported_operation();
        }
    }
}

/// The source of a stream of a view.
struct OfPairs<K: Object, V: Object, T: Object> {
    pairs: Box<dyn Source<Rc<Pair<K, V>>>>,
    view: Rc<MapView<K, V, T>>,
}

impl<K: Object, V: Object, T: Object> Source<T> for OfPairs<K, V, T> {
    fn size(&mut self) -> Option<i64> {
        self.pairs.size()
    }

    fn all(&mut self, to: &mut Action<'_, T>) -> Step {
        let view = &self.view;
        self.pairs.all(&mut |pair| to((view.of)(&view.map, pair)))
    }

    fn one(&mut self, to: &mut Action<'_, T>) -> Result<bool, Throwable> {
        let view = &self.view;
        self.pairs.one(&mut |pair| to((view.of)(&view.map, pair)))
    }

    fn in_any_order(&mut self, varied: &Varied) {
        self.pairs.in_any_order(varied);
    }
}

/// The iterator of a view, over that of its map.
struct Elements<K: Object, V: Object, T: Object> {
    it: Iterator<Rc<Pair<K, V>>>,
    view: Rc<MapView<K, V, T>>,
}

impl<K: Object, V: Object, T: Object> Iterate<T> for Elements<K, V, T> {
    fn has_next(&self) -> bool {
        self.it.has_next()
    }

    fn next(&self) -> Result<T, Throwable> {
        let pair = self.it.next()?;
        Ok((self.view.of)(&self.view.map, pair))
    }

    fn remove(&self) -> Result<(), Throwable> {
        self.it.remove()
    }
}
