//! `java.util.Set`.

use std::rc::Rc;

use super::collection::{CollectionOps, Sort, collection_handle, remove_where};
use super::map::{By, MapOps, View};
use super::stream_sources::Start;
use super::{Collection, Comparator, Iterator, Object, OrThrow, ToCollection, fixed_set};

/// A `Set<T>`, whatever made it: `HashSet::new()`, `LinkedHashSet::new()`,
/// `EnumSet::none_of()`, [`Set::of`], the keys of a map, or a
/// [`TreeSet`](super::TreeSet) with `.into()`. Copies are the same set.
///
/// A walk is in the JDK's order. Where that changes from run to run
/// ([`Set::of`] with two or more elements, a `HashSet` of enums or of
/// objects without a `hashCode`) it stops the program.
pub struct Set<T: Object>(pub(super) Rc<dyn CollectionOps<T>>);

collection_handle!(Set);

impl<T: Object> Set<T> {
    /// `Set.of(a, b)`: it cannot be changed and holds no `null`;
    /// `IllegalArgumentException: duplicate element: a`, thrown.
    pub fn of(elements: impl IntoIterator<Item = T>) -> Set<T> {
        fixed_set::set_of(elements.into_iter().collect())
    }

    /// `Set.copyOf(c)`: it cannot be changed and holds no `null`.
    pub fn copy_of(c: &impl ToCollection<T>) -> Set<T> {
        fixed_set::set_copy_of(&c.to_collection())
    }
}

/// A set that is the keys of a map of its own: a `HashSet`, a `TreeSet`.
pub(super) struct SetOf<T: Object> {
    map: Rc<dyn MapOps<T, ()>>,
    class: &'static str,
}

impl<T: Object> SetOf<T> {
    pub(super) fn new(class: &'static str, map: Rc<dyn MapOps<T, ()>>) -> SetOf<T> {
        SetOf { map, class }
    }
}

impl<T: Object> CollectionOps<T> for SetOf<T> {
    fn class_name(&self) -> &'static str {
        self.class
    }

    fn sort_of(&self) -> Sort {
        Sort::Set
    }

    fn order(self: Rc<Self>) -> Option<Option<Comparator<T>>> {
        self.map.order()
    }

    fn size(&self) -> i32 {
        self.map.size()
    }

    fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The handles that a `TreeSet` makes of its map are one set.
    fn view_of(&self) -> Option<(*const (), View)> {
        Some((Rc::as_ptr(&self.map).cast(), View::Keys))
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        super::views::keys(self.map.clone()).iterator()
    }

    fn source(self: Rc<Self>) -> Start<T> {
        super::views::keys(self.map.clone()).source()
    }

    fn varies(&self) -> bool {
        self.map.varies()
    }

    fn in_any_order(self: Rc<Self>) -> Vec<T> {
        super::views::keys(self.map.clone()).in_any_order()
    }

    fn wait(&self, waits: bool) {
        self.map.wait(waits);
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.map.find(x).is_some()
    }

    fn add(self: Rc<Self>, x: T) -> bool {
        self.map.put(x, ()).is_none()
    }

    /// The size of a part of a tree asks its comparator, so it is asked for
    /// where the JDK does and nowhere else.
    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        let is_tree = self.map.order().is_some();
        if is_tree && self.size() == 0 && other.size() > 0 && other.0.sort_of() == Sort::Set {
            if let Some(order) = other.0.clone().order() {
                let elements = || other.into_iter().take(other.size() as usize);
                let entries = || elements().map(|x| (x, ())).collect();
                if self.map.fill_sorted(&order, &entries) {
                    return true;
                }
            }
        }
        if other.0.varies() {
            let size = self.size();
            let entries = other.any_order().map(|x| (x, ()));
            if self.map.put_in_any_order(entries.collect(), By::Put) {
                return self.size() > size;
            }
        }
        let mut changed = false;
        for x in other {
            changed |= self.map.put(x, ()).is_none();
        }
        changed
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        self.map.remove(x).is_some()
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        remove_all_of_set(&(self as Rc<dyn CollectionOps<T>>), other)
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        retain_all(&(self as Rc<dyn CollectionOps<T>>), other)
    }

    fn clear(self: Rc<Self>) {
        self.map.clone().clear();
    }
}

/// `AbstractSet.removeAll`: it walks over the smaller of the two.
pub(super) fn remove_all_of_set<T: Object>(
    set: &Rc<dyn CollectionOps<T>>,
    other: &Collection<T>,
) -> bool {
    if set.size() > other.size() {
        let was_there = |x: &T| set.clone().remove(x);
        return other.any_order().filter(was_there).count() > 0;
    }
    keep_where(set, |x| !other.contains(x))
}

/// `AbstractCollection.retainAll`.
pub(super) fn retain_all<T: Object>(set: &Rc<dyn CollectionOps<T>>, other: &Collection<T>) -> bool {
    keep_where(set, |x| other.contains(x))
}

fn keep_where<T: Object>(set: &Rc<dyn CollectionOps<T>>, keep: impl Fn(&T) -> bool) -> bool {
    if set.varies() {
        let elements = set.clone().in_any_order().into_iter();
        let removed = elements.filter(|x| !keep(x) && set.clone().remove(x));
        return removed.count() > 0;
    }
    remove_where(&set.clone().iterator(), &mut |x| Ok(!keep(&x))).or_throw()
}
