//! Sets that cannot be changed: `Set.of` and those of `Collections`.

use std::cell::Cell;
use std::rc::Rc;

use super::collection::{Action, CollectionOps, Sort, Test, add_none};
use super::entry::{Pair, Slot};
use super::exceptions::{
    illegal_argument, illegal_state, no_such_element, null_pointer, null_pointer_message,
    unsupported_operation,
};
use super::fixed_list::Fixed;
use super::set::{remove_all_of_set, retain_all};
use super::sorted_set::SortedSetOps;
use super::stream_sources::Start;
use super::sub_map::Bound;
use super::{
    Collection, Comparator, Iterate, Iterator, Object, Set, Throwable, TreeSet, hash, throw,
    unsupported,
};

/// `NullPointerException` for a call on `null` in the JDK's own code, which
/// has `name` for it.
pub(super) fn null_called(call: &str, name: &str) -> ! {
    let message = [
        "Cannot invoke \"Object.",
        call,
        "\" because \"",
        name,
        "\" is null",
    ];
    throw(null_pointer_message(&message.concat()))
}

fn duplicate(message: &str, x: &impl Object) -> Throwable {
    illegal_argument(super::JString::new(message).concat(x.to_jstring()))
}

/// What is under `Set.of` and `Map.of`: twice as many places as entries. A key
/// is looked for from the place of its hash code on, and every key on the way
/// is asked, also one with another hash code and the same object.
pub(super) struct Probed<K, V> {
    places: Vec<Slot<K, V>>,
    /// The hash codes of the keys in the places.
    hashes: Vec<i32>,
    len: usize,
    /// Whether the keys have other places in another run.
    varies: bool,
}

impl<K: Object, V: Object> Probed<K, V> {
    /// So few entries that no key has a place: a set of `Set.of` with at most
    /// two elements and a set or a map of one ask for `equals` only.
    pub(super) fn few(entries: impl IntoIterator<Item = (K, V)>) -> Probed<K, V> {
        let pairs = entries.into_iter().map(|(k, v)| Some(Pair::new(k, v)));
        let places: Vec<_> = pairs.collect();
        Probed {
            len: places.len(),
            places,
            hashes: Vec::new(),
            varies: false,
        }
    }

    /// No entries yet, and room for `count` of them. `varies` says that they
    /// come in an order that changes from run to run.
    pub(super) fn for_entries(count: usize, varies: bool) -> Probed<K, V> {
        let places = std::iter::repeat_with(|| None);
        Probed {
            places: places.take(2 * count).collect(),
            hashes: vec![0; 2 * count],
            len: 0,
            varies,
        }
    }

    /// A key that is there is an `IllegalArgumentException` with `message`.
    pub(super) fn add_new(&mut self, key: K, value: V, message: &str) {
        let (hash, varies) = hash::of_key(&key);
        self.varies |= varies;
        match self.probe(&key, hash, varies) {
            Ok(_) => throw(duplicate(message, &key)),
            Err(free) => {
                self.places[free] = Some(Pair::new(key, value));
                self.hashes[free] = hash;
                self.len += 1;
            }
        }
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// The entries in the order of their places.
    pub(super) fn pairs(&self) -> impl std::iter::Iterator<Item = &Rc<Pair<K, V>>> {
        self.places.iter().flatten()
    }

    pub(super) fn find(&self, key: &K) -> Option<&Rc<Pair<K, V>>> {
        let (hash, varies) = hash::of_key(key);
        let at = self.probe(key, hash, varies).ok()?;
        self.places[at].as_ref()
    }

    /// Where `key` is, or the free place that it would get.
    fn probe(&self, key: &K, hash: i32, varies: bool) -> Result<usize, usize> {
        let count = self.places.len();
        let first = hash.rem_euclid(count as i32) as usize;
        let mut places = (first..count).chain(0..first);
        let varies = varies || self.varies;
        if varies && key.asks() {
            let free = places.find(|at| self.places[*at].is_none());
            return self.ask_all(key, hash).ok_or(free.unwrap_or(first));
        }
        for at in places {
            match &self.places[at] {
                None => return Err(at),
                // Whether one with another hash code is on the way is chance.
                Some(_) if varies && self.hashes[at] != hash => {}
                Some(pair) if key.equals(&pair.key()) => return Ok(at),
                Some(_) => {}
            }
        }
        unreachable!("half of the places are free")
    }

    /// Where `key` is when its `equals` is that of the program and the places
    /// change from run to run, and with them the keys that Java asks. The
    /// answer is always the same where the hash codes fit the `equals`.
    fn ask_all(&self, key: &K, hash: i32) -> Option<usize> {
        let keys = self.places.iter().enumerate();
        let keys = keys.filter_map(|(at, pair)| Some((at, pair.as_ref()?)));
        let mut equal = keys.filter(|(_, pair)| key.equals(&pair.key()));
        let (at, _) = equal.next()?;
        if self.hashes[at] != hash || equal.next().is_some() {
            unsupported(
                "an equals of the keys of Set.of or Map.of that their hashCode does not fit, where the answer changes from run to run,",
            );
        }
        Some(at)
    }
}

struct FixedSet<T> {
    made_by: Fixed,
    elements: Probed<T, ()>,
}

/// `Set.of(elements)`.
pub(super) fn set_of<T: Object>(elements: Vec<T>) -> Set<T> {
    set_of_all(elements, false)
}

/// The same for elements whose order may change from run to run.
pub(super) fn set_of_all<T: Object>(elements: Vec<T>, varies: bool) -> Set<T> {
    if elements.len() > 2 {
        let mut table = Probed::for_entries(elements.len(), varies);
        for x in elements {
            if x.is_null() {
                null_called("hashCode()", "pe");
            }
            table.add_new(x, (), "duplicate element: ");
        }
        return set(Fixed::Of, table);
    }
    if elements.last().is_some_and(Object::is_null) {
        null_pointer();
    }
    if let [first, second] = &elements[..] {
        if first.is_null() {
            null_called("equals(Object)", "e0");
        }
        if first.equals(second) {
            throw(duplicate("duplicate element: ", first));
        }
    }
    set(Fixed::Of, few(elements))
}

fn few<T: Object>(elements: impl IntoIterator<Item = T>) -> Probed<T, ()> {
    Probed::few(elements.into_iter().map(|x| (x, ())))
}

fn set<T: Object>(made_by: Fixed, elements: Probed<T, ()>) -> Set<T> {
    Set(Rc::new(FixedSet { made_by, elements }))
}

/// `Set.copyOf(c)`: the same set when it is one of `Set.of`.
pub(super) fn set_copy_of<T: Object>(c: &Collection<T>) -> Set<T> {
    if c.0
        .class_name()
        .starts_with("java.util.ImmutableCollections$Set")
    {
        return Set(c.0.clone());
    }
    if c.is_empty() {
        return set_of(Vec::new());
    }
    // In the JDK too the elements go through a `HashSet`.
    let elements = super::HashSet::from(c);
    let varies = elements.0.varies();
    set_of_all(elements.0.in_any_order(), varies)
}

/// `Collections.emptySet()`.
pub(super) fn empty_set<T: Object>() -> Set<T> {
    set(Fixed::Empty, few([]))
}

/// `Collections.singleton(x)`.
pub(super) fn singleton<T: Object>(x: T) -> Set<T> {
    set(Fixed::Single, few([x]))
}

impl<T: Object> FixedSet<T> {
    /// Throws for a set of `Set.of`, which also refuses a change of nothing.
    fn check(&self) {
        if self.made_by == Fixed::Of {
            unsupported_operation();
        }
    }
}

impl<T: Object> CollectionOps<T> for FixedSet<T> {
    fn class_name(&self) -> &'static str {
        match self.made_by {
            Fixed::Empty => "java.util.Collections$EmptySet",
            Fixed::Single => "java.util.Collections$SingletonSet",
            _ if (1..=2).contains(&self.elements.len()) => "java.util.ImmutableCollections$Set12",
            _ => "java.util.ImmutableCollections$SetN",
        }
    }

    fn is_empty_one(&self) -> bool {
        self.made_by == Fixed::Empty
    }

    fn sort_of(&self) -> Sort {
        Sort::Set
    }

    fn shared(&self) -> Option<&'static str> {
        (self.elements.len() == 0).then(|| self.class_name())
    }

    fn size(&self) -> i32 {
        self.elements.len() as i32
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        if self.varies() {
            unsupported("the order of this Set.of, which changes from run to run,");
        }
        let made_by = self.made_by;
        fixed_iterator(self.in_any_order(), made_by)
    }

    fn varies(&self) -> bool {
        self.elements.len() > 1
    }

    fn in_any_order(self: Rc<Self>) -> Vec<T> {
        self.elements.pairs().map(|pair| pair.key()).collect()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        if self.made_by == Fixed::Of && x.is_null() {
            match self.elements.len() {
                1 | 2 => null_called("equals(Object)", "o"),
                _ => null_pointer(),
            }
        }
        if self.elements.len() > 2 {
            return self.elements.find(x).is_some();
        }
        let mut elements = self.elements.pairs().map(|pair| pair.key());
        elements.next().is_some_and(|first| x.equals(&first))
            || elements.next().is_some_and(|second| second.equals(x))
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.check();
        add_none(other)
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        self.check();
        if self.contains(x) {
            unsupported_operation();
        }
        false
    }

    fn remove_if(self: Rc<Self>, _test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        if self.made_by != Fixed::Empty {
            unsupported_operation();
        }
        Ok(false)
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.check();
        remove_all_of_set(&(self as Rc<dyn CollectionOps<T>>), other)
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.check();
        retain_all(&(self as Rc<dyn CollectionOps<T>>), other)
    }

    fn clear(self: Rc<Self>) {
        if self.made_by != Fixed::Empty {
            unsupported_operation();
        }
    }
}

/// The iterator over what cannot be changed.
pub(super) fn fixed_iterator<T: Clone + 'static>(elements: Vec<T>, made_by: Fixed) -> Iterator<T> {
    Iterator::new(Elements {
        elements,
        made_by,
        next: Cell::new(0),
    })
}

struct Elements<T> {
    elements: Vec<T>,
    made_by: Fixed,
    next: Cell<usize>,
}

impl<T: Clone> Iterate<T> for Elements<T> {
    fn has_next(&self) -> bool {
        self.next.get() < self.elements.len()
    }

    fn next(&self) -> Result<T, Throwable> {
        let next = self.elements.get(self.next.get());
        let next = next.cloned().ok_or_else(no_such_element)?;
        self.next.set(self.next.get() + 1);
        Ok(next)
    }

    fn remove(&self) -> Result<(), Throwable> {
        const UNSUPPORTED: &str = "java.lang.UnsupportedOperationException";
        Err(match self.made_by {
            Fixed::Empty => illegal_state(),
            Fixed::Single => Throwable::without_message(UNSUPPORTED),
            _ => Throwable::new(UNSUPPORTED, "remove"),
        })
    }
}

// ------------------------------------------- views that cannot change it

/// The iterator of an unmodifiable view.
pub(super) fn read_only_iterator<T: 'static>(it: Iterator<T>) -> Iterator<T> {
    Iterator::new(ReadOnlyIterator(it))
}

struct ReadOnlyIterator<T>(Iterator<T>);

impl<T> Iterate<T> for ReadOnlyIterator<T> {
    fn has_next(&self) -> bool {
        self.0.has_next()
    }

    fn next(&self) -> Result<T, Throwable> {
        self.0.next()
    }

    fn remove(&self) -> Result<(), Throwable> {
        unsupported_operation()
    }
}

struct ReadOnly<T: Object> {
    of: Collection<T>,
    class: &'static str,
}

const SET: &str = "java.util.Collections$UnmodifiableSet";
const SORTED_SET: &str = "java.util.Collections$UnmodifiableSortedSet";
const COLLECTION: &str = "java.util.Collections$UnmodifiableCollection";

/// `of` itself when it is of that class already.
fn read_only<T: Object>(of: &Collection<T>, class: &'static str) -> Rc<dyn CollectionOps<T>> {
    if of.0.class_name() == class {
        return of.0.clone();
    }
    let of = of.clone();
    Rc::new(ReadOnly { of, class })
}

/// `Collections.unmodifiableSet(set)`.
pub(super) fn read_only_set<T: Object>(set: &Set<T>) -> Set<T> {
    Set(read_only(&Collection(set.0.clone()), SET))
}

/// `Collections.unmodifiableCollection(c)`.
pub(super) fn read_only_collection<T: Object>(c: &Collection<T>) -> Collection<T> {
    Collection(read_only(c, COLLECTION))
}

impl<T: Object> CollectionOps<T> for ReadOnly<T> {
    fn class_name(&self) -> &'static str {
        self.class
    }

    fn sort_of(&self) -> Sort {
        if self.class == COLLECTION {
            Sort::Other
        } else {
            Sort::Set
        }
    }

    fn viewed(&self) -> Option<Collection<T>> {
        (self.class != COLLECTION).then(|| self.of.clone())
    }

    fn told_by(&self) -> Option<Collection<T>> {
        Some(self.of.clone())
    }

    fn order(self: Rc<Self>) -> Option<Option<Comparator<T>>> {
        self.of
            .0
            .clone()
            .order()
            .filter(|_| self.class == SORTED_SET)
    }

    fn size(&self) -> i32 {
        self.of.size()
    }

    fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        read_only_iterator(self.of.iterator())
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        self.of.0.clone().to_vec()
    }

    fn varies(&self) -> bool {
        self.of.0.varies()
    }

    fn in_any_order(self: Rc<Self>) -> Vec<T> {
        self.of.0.clone().in_any_order()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.of.contains(x)
    }

    fn add_all(self: Rc<Self>, _other: &Collection<T>) -> bool {
        unsupported_operation()
    }

    fn remove(self: Rc<Self>, _x: &T) -> bool {
        unsupported_operation()
    }

    fn remove_if(self: Rc<Self>, _test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        unsupported_operation()
    }

    fn remove_all(self: Rc<Self>, _other: &Collection<T>) -> bool {
        unsupported_operation()
    }

    fn retain_all(self: Rc<Self>, _other: &Collection<T>) -> bool {
        unsupported_operation()
    }

    fn clear(self: Rc<Self>) {
        unsupported_operation()
    }

    fn source(self: Rc<Self>) -> Start<T> {
        self.of.0.clone().source()
    }

    fn for_each(self: Rc<Self>, action: &mut Action<'_, T>) -> Result<(), Throwable> {
        self.of.0.clone().for_each(action)
    }
}

/// `Collections.unmodifiableSortedSet(set)`.
pub(super) fn read_only_sorted_set<T: Object>(set: &TreeSet<T>) -> TreeSet<T> {
    if set.0.class_name() == SORTED_SET {
        return set.clone();
    }
    TreeSet::over(Rc::new(ReadOnlySorted(set.ops().clone())))
}

struct ReadOnlySorted<T>(Rc<dyn SortedSetOps<T>>);

impl<T: Object> SortedSetOps<T> for ReadOnlySorted<T> {
    fn set(&self) -> Set<T> {
        Set(read_only(&Collection(self.0.set().0), SORTED_SET))
    }

    fn end(&self, side: usize) -> Option<T> {
        self.0.end(side)
    }

    fn near(&self, x: &T, side: usize, inclusive: bool) -> Option<T> {
        self.0.near(x, side, inclusive)
    }

    fn poll(&self, _side: usize) -> Option<T> {
        unsupported_operation()
    }

    fn part(&self, from: Bound<T>, to: Bound<T>) -> Result<Rc<dyn SortedSetOps<T>>, Throwable> {
        Ok(Rc::new(ReadOnlySorted(self.0.part(from, to)?)))
    }

    fn turned(&self) -> Rc<dyn SortedSetOps<T>> {
        Rc::new(ReadOnlySorted(self.0.turned()))
    }
}
