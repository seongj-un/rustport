//! `java.util.Collection`: what all collections can do.

use std::rc::Rc;

use super::erased::{Erased, Family};
use super::exceptions::{concurrent_modification, unsupported_operation};
use super::map::{View, holds};
use super::object::same_or_equal;
use super::pipeline::Facts;
use super::stream_sources::{ByIterator, OfCollection, Start};
use super::{
    Comparator, Iterator, JString, List, Object, OrThrow, Set, Throwable, V, hash, throw,
    unsupported,
};

/// A collection whose static type is `Collection<T>`: a list, a set, a
/// queue, or the values of a map. Every other handle becomes one with
/// `.into()`, and is still the same collection.
pub struct Collection<T: Object>(pub(super) Rc<dyn CollectionOps<T>>);

/// What a method takes for a `Collection<? extends T>`: any handle of a
/// collection.
pub trait ToCollection<T: Object> {
    /// The same collection as a [`Collection`].
    fn to_collection(&self) -> Collection<T>;
}

/// Whether a collection is a `List` or a `Set`, which are equal by their
/// elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sort {
    List,
    Set,
    Other,
}

/// What a kind of collection does in its own way. The rest is as in
/// `AbstractCollection`: made of the iterator. No method runs code of the
/// program (`equals`, a closure) while anything is borrowed.
pub(super) trait CollectionOps<T: Object>: 'static {
    fn class_name(&self) -> &'static str;

    fn sort_of(&self) -> Sort {
        Sort::Other
    }

    /// The order of a sorted set or a priority queue: `None` in it is the
    /// natural one.
    fn order(self: Rc<Self>) -> Option<Option<Comparator<T>>> {
        None
    }

    /// What makes this one, where the JDK has only one object for all that
    /// it makes with this content, as for `List.of()`.
    fn shared(&self) -> Option<&'static str> {
        None
    }

    /// This same list, for one that is a `List`.
    fn as_list(self: Rc<Self>) -> Option<List<T>> {
        None
    }

    /// Itself, when `List.of` made it.
    fn list_of(self: Rc<Self>) -> Option<List<T>> {
        None
    }

    fn size(&self) -> i32;

    fn is_empty(&self) -> bool {
        self.size() == 0
    }

    /// The map this is a view of, by its address, and which view it is. The
    /// JDK makes each view once.
    fn view_of(&self) -> Option<(*const (), View)> {
        None
    }

    /// The list or the set whose `equals` an unmodifiable view of it asks.
    fn viewed(&self) -> Option<Collection<T>> {
        None
    }

    /// The collection whose `toString` an unmodifiable view of it asks.
    fn told_by(&self) -> Option<Collection<T>> {
        self.viewed()
    }

    /// Whether this is an empty one of `Collections`, or an unmodifiable view
    /// of one: its `containsAll` asks only whether the other is empty.
    fn is_empty_one(&self) -> bool {
        self.told_by().is_some_and(|of| of.0.is_empty_one())
    }

    /// Whether `equals` is `false` where `contains` throws a
    /// `NullPointerException` or a `ClassCastException`.
    fn equals_all(&self) -> bool {
        true
    }

    fn iterator(self: Rc<Self>) -> Iterator<T>;

    /// What a stream takes its elements from.
    fn source(self: Rc<Self>) -> Start<T> {
        let distinct = self.sort_of() == Sort::Set;
        let facts = Facts {
            distinct,
            natural: distinct && matches!(self.clone().order(), Some(None)),
            short: false,
        };
        (Box::new(ByIterator::new(OfCollection(self))), facts)
    }

    /// `toArray`, which asks for the size first: that of a part of a tree
    /// asks its comparator.
    fn to_vec(self: Rc<Self>) -> Vec<T> {
        self.size();
        self.iterator().into_iter().collect()
    }

    /// Whether a walk stops, since the JDK's order changes from run to run.
    fn varies(&self) -> bool {
        false
    }

    /// The elements where their order does not matter.
    fn in_any_order(self: Rc<Self>) -> Vec<T> {
        self.to_vec()
    }

    /// Says that a collector keeps elements for this one, or that they come
    /// now.
    fn wait(&self, _waits: bool) {}

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.iterator().into_iter().any(|y| x.equals(&y))
    }

    fn add(self: Rc<Self>, _x: T) -> bool {
        unsupported_operation()
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        let mut changed = false;
        for x in other {
            changed |= self.clone().add(x);
        }
        changed
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        remove_one(&self.iterator(), x)
    }

    fn remove_if(self: Rc<Self>, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        remove_where(&self.iterator(), test)
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        remove_where(&self.iterator(), &mut |x| Ok(other.contains(&x))).or_throw()
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        remove_where(&self.iterator(), &mut |x| Ok(!other.contains(&x))).or_throw()
    }

    fn clear(self: Rc<Self>) {
        let it = self.iterator();
        for _ in &it {
            it.remove().or_throw();
        }
    }

    fn for_each(self: Rc<Self>, action: &mut Action<'_, T>) -> Result<(), Throwable> {
        each(&self.iterator(), action)
    }
}

/// `remove(x)` by an iterator.
pub(super) fn remove_one<T: Object>(it: &Iterator<T>, x: &T) -> bool {
    for y in it {
        if x.equals(&y) {
            it.remove().or_throw();
            return true;
        }
    }
    false
}

/// `removeIf` by an iterator.
pub(super) fn remove_where<T>(it: &Iterator<T>, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
    let mut changed = false;
    while it.has_next() {
        if test(it.next()?)? {
            it.remove()?;
            changed = true;
        }
    }
    Ok(changed)
}

/// `forEach` by an iterator.
pub(super) fn each<T>(it: &Iterator<T>, action: &mut Action<'_, T>) -> Result<(), Throwable> {
    while it.has_next() {
        action(it.next()?)?;
    }
    Ok(())
}

pub(super) type Test<'a, T> = dyn FnMut(T) -> Result<bool, Throwable> + 'a;
pub(super) type Action<'a, T> = dyn FnMut(T) -> Result<(), Throwable> + 'a;

/// The methods every handle of a collection has, and what makes it usable
/// as one. The first field is an `Rc` of its operations.
macro_rules! collection_handle {
    ($handle:ident) => {
        impl<T: Object> Clone for $handle<T> {
            fn clone(&self) -> $handle<T> {
                $handle(self.0.clone())
            }
        }

        impl<T: Object> $handle<T> {
            /// `c.size()`.
            pub fn size(&self) -> i32 {
                self.0.size()
            }

            /// `c.isEmpty()`.
            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }

            /// `c.contains(x)`.
            pub fn contains(&self, x: &T) -> bool {
                self.0.clone().contains(x)
            }

            /// `c.containsAll(other)`.
            pub fn contains_all(&self, other: &impl super::ToCollection<T>) -> bool {
                let other = other.to_collection();
                if self.0.is_empty_one() {
                    return other.is_empty();
                }
                other.any_order().all(|x| self.contains(&x))
            }

            /// `c.add(x)`: whether it changed the collection.
            pub fn add(&self, x: T) -> bool {
                self.0.clone().add(x)
            }

            /// `c.addAll(other)`.
            pub fn add_all(&self, other: &impl super::ToCollection<T>) -> bool {
                self.0.clone().add_all(&other.to_collection())
            }

            /// `c.remove(x)` for an object: the first that equals it.
            pub fn remove(&self, x: &T) -> bool {
                self.0.clone().remove(x)
            }

            /// `c.removeAll(other)`: every element that `other` contains.
            pub fn remove_all(&self, other: &impl super::ToCollection<T>) -> bool {
                self.0.clone().remove_all(&other.to_collection())
            }

            /// `c.retainAll(other)`: keeps what `other` contains.
            pub fn retain_all(&self, other: &impl super::ToCollection<T>) -> bool {
                self.0.clone().retain_all(&other.to_collection())
            }

            /// `c.removeIf(test)`: `c.remove_if(|x| Ok(x < 0))?`.
            pub fn remove_if(
                &self,
                mut test: impl FnMut(T) -> Result<bool, super::Throwable>,
            ) -> Result<bool, super::Throwable> {
                self.0.clone().remove_if(&mut test)
            }

            /// `c.clear()`.
            pub fn clear(&self) {
                self.0.clone().clear();
            }

            /// `c.forEach(action)`: `c.for_each(|x| { ..; Ok(()) })?`.
            pub fn for_each(
                &self,
                mut action: impl FnMut(T) -> Result<(), super::Throwable>,
            ) -> Result<(), super::Throwable> {
                self.0.clone().for_each(&mut action)
            }

            /// `c.toArray()`, `c.toArray(new T[0])`, `c.toArray(T[]::new)`.
            pub fn to_array(&self) -> super::Array<T> {
                self.0.clone().to_vec().into()
            }

            /// `c.iterator()`.
            pub fn iterator(&self) -> super::Iterator<T> {
                self.0.clone().iterator()
            }

            /// `c.stream()`. It looks at the elements when its last operation
            /// asks for them.
            pub fn stream(&self) -> super::Stream<'static, T> {
                let (source, facts) = self.0.clone().source();
                super::Stream(super::pipeline::Pipe::of_box(source, facts))
            }

            /// `c == other`: the same collection.
            pub fn same(&self, other: &$handle<T>) -> bool {
                let (a, b) = (&self.0, &other.0);
                std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b))
                    || a.shared().is_some() && a.shared() == b.shared()
                    || a.view_of().is_some() && a.view_of() == b.view_of()
            }
        }

        impl<T: Object> super::ToCollection<T> for $handle<T> {
            fn to_collection(&self) -> super::Collection<T> {
                super::Collection(self.0.clone())
            }
        }

        /// `for (T x : c)`: a change of the collection in the loop is a
        /// `ConcurrentModificationException`, thrown.
        impl<T: Object> IntoIterator for &$handle<T> {
            type Item = T;
            type IntoIter = super::iterator::Elements<T>;

            fn into_iter(self) -> super::iterator::Elements<T> {
                self.iterator().into_iter()
            }
        }

        impl<T: Object> IntoIterator for $handle<T> {
            type Item = T;
            type IntoIter = super::iterator::Elements<T>;

            fn into_iter(self) -> super::iterator::Elements<T> {
                self.iterator().into_iter()
            }
        }

        impl<T: Object> std::fmt::Debug for $handle<T> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", self.to_jstring())
            }
        }
    };
}
pub(super) use collection_handle;

/// A handle that is another one with more methods: a `Stack` is a `List`.
/// The first field is the other one, which is also what an `Object` holds.
/// `$is` says whether that is of the class.
macro_rules! wider_handle {
    ($handle:ident => $wider:ident, $is:expr) => {
        impl<T: Object> std::ops::Deref for $handle<T> {
            type Target = super::$wider<T>;

            fn deref(&self) -> &super::$wider<T> {
                &self.0
            }
        }

        impl<T: Object> super::ToCollection<T> for $handle<T> {
            fn to_collection(&self) -> super::Collection<T> {
                self.0.to_collection()
            }
        }

        impl<T: Object> From<$handle<T>> for super::$wider<T> {
            fn from(c: $handle<T>) -> super::$wider<T> {
                c.0
            }
        }

        impl<T: Object> IntoIterator for &$handle<T> {
            type Item = T;
            type IntoIter = super::iterator::Elements<T>;

            fn into_iter(self) -> super::iterator::Elements<T> {
                self.0.iterator().into_iter()
            }
        }

        impl<T: Object> IntoIterator for $handle<T> {
            type Item = T;
            type IntoIter = super::iterator::Elements<T>;

            fn into_iter(self) -> super::iterator::Elements<T> {
                self.0.iterator().into_iter()
            }
        }

        impl<T: Object> Object for $handle<T> {
            fn class_name(&self) -> &str {
                self.0.class_name()
            }

            fn equals(&self, other: &Self) -> bool {
                self.0.equals(&other.0)
            }

            fn hash_code(&self) -> i32 {
                self.0.hash_code()
            }

            fn to_jstring(&self) -> JString {
                self.0.to_jstring()
            }

            fn same(&self, other: &Self) -> bool {
                self.0.same(&other.0)
            }

            fn to_v(&self) -> super::V {
                self.0.to_v()
            }

            fn erased(&self) -> Option<super::erased::Erased> {
                self.0.erased()
            }

            fn narrowed(held: &super::erased::Erased) -> Option<Self> {
                let is: fn(&super::erased::Erased) -> bool = $is;
                is(held).then(|| held.cannot_give(stringify!($handle)))
            }
        }

        impl<T: Object> std::fmt::Debug for $handle<T> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Debug::fmt(&self.0, f)
            }
        }
    };
}
pub(super) use wider_handle;

/// What an `Object` holds of a list or a set: the handle of all lists, or of
/// all sets.
fn held<T: Object>(c: &Collection<T>) -> Option<V> {
    if let Some(list) = c.0.clone().as_list() {
        return Some(V::Object(Rc::new(list)));
    }
    (c.0.sort_of() == Sort::Set).then(|| V::Object(Rc::new(Set(c.0.clone()))))
}

const DEQUES: &[&str] = &["java.util.LinkedList", "java.util.ArrayDeque"];
const QUEUES: &[&str] = &[
    "java.util.LinkedList",
    "java.util.ArrayDeque",
    "java.util.PriorityQueue",
];

macro_rules! object_of_collection {
    ($($handle:ident: $narrowed:expr),*) => {$(
        /// Lists are equal when their elements are, in order, and sets when
        /// they have the same. Any other collection equals only itself.
        impl<T: Object> Object for super::$handle<T> {
            fn class_name(&self) -> &str {
                self.0.class_name()
            }

            fn equals(&self, other: &Self) -> bool {
                equal(&self.to_collection(), &other.to_collection())
            }

            fn hash_code(&self) -> i32 {
                hash_code(&self.to_collection())
            }

            fn to_jstring(&self) -> JString {
                text(&self.to_collection())
            }

            fn same(&self, other: &Self) -> bool {
                self.same(other)
            }

            fn to_v(&self) -> V {
                held(&self.to_collection()).unwrap_or_else(|| V::Object(Rc::new(self.clone())))
            }

            fn erased(&self) -> Option<Erased> {
                Erased::collection(self.to_collection())
            }

            fn narrowed(held: &Erased) -> Option<Self> {
                let narrowed: fn(&Erased) -> Option<Self> = $narrowed;
                narrowed(held)
            }
        }
    )*};
}

object_of_collection!(
    List: |held| match held.family() {
        Family::List => held.give::<Collection<T>>("List").0.as_list(),
        _ => None,
    },
    Set: |held| match held.family() {
        Family::Set => Some(Set(held.give::<Collection<T>>("Set").0)),
        _ => None,
    },
    Collection: |held| match held.family() {
        Family::Map | Family::Entry | Family::Optional => None,
        _ => Some(held.give("Collection")),
    },
    Queue: |held| held.is_class(QUEUES).then(|| held.cannot_give("Queue")),
    Deque: |held| held.is_class(DEQUES).then(|| held.cannot_give("Deque"))
);

macro_rules! into_collection {
    ($($handle:ident),*) => {$(
        impl<T: Object> From<super::$handle<T>> for Collection<T> {
            fn from(c: super::$handle<T>) -> Collection<T> {
                c.to_collection()
            }
        }
    )*};
}

into_collection!(List, LinkedList, Stack, Set, TreeSet, Queue, Deque);

collection_handle!(Collection);

impl<T: Object> Collection<T> {
    /// The elements where their order does not matter.
    pub(super) fn any_order(&self) -> Box<dyn std::iter::Iterator<Item = T>> {
        match self.0.varies() {
            true => Box::new(self.0.clone().in_any_order().into_iter()),
            false => Box::new(self.into_iter()),
        }
    }
}

/// `addAll` of a collection whose `add` throws. It walks the other one, and
/// that asks the comparator of a part of a tree more than `isEmpty` does.
pub(super) fn add_none<T: Object>(other: &Collection<T>) -> bool {
    if other.any_order().next().is_some() {
        unsupported_operation();
    }
    false
}

pub(super) fn equal<T: Object>(a: &Collection<T>, b: &Collection<T>) -> bool {
    if a.same(b) {
        return true;
    }
    if let Some(a) = a.0.viewed() {
        return equal(&a, b);
    }
    match (a.0.sort_of(), b.0.sort_of()) {
        (Sort::List, Sort::List) => equal_lists(a, b),
        (Sort::Set, Sort::Set) if b.size() != a.size() => false,
        (Sort::Set, Sort::Set) if a.0.equals_all() => holds(|| a.contains_all(b)),
        (Sort::Set, Sort::Set) => a.contains_all(b),
        _ => false,
    }
}

fn equal_lists<T: Object>(a: &Collection<T>, b: &Collection<T>) -> bool {
    equal_walks::<T>(&Walk::new(a, |x| x), &Walk::new(b, |x| x))
}

/// A list on the way through `equals`, which sees its elements as an `X`.
pub(super) trait Walked<X> {
    fn kind(&self) -> ListKind;
    fn size(&self) -> i32;
    fn has_next(&self) -> bool;
    fn next(&self) -> X;
    /// Throws when the list was changed on the way.
    fn check(&self);
}

struct Walk<T: Object, X> {
    list: Collection<T>,
    guard: Guard<T>,
    it: Iterator<T>,
    seen: fn(T) -> X,
}

impl<T: Object, X> Walk<T, X> {
    fn new(list: &Collection<T>, seen: fn(T) -> X) -> Walk<T, X> {
        Walk {
            guard: Guard::new(list),
            it: list.iterator(),
            list: list.clone(),
            seen,
        }
    }
}

impl<T: Object, X> Walked<X> for Walk<T, X> {
    fn kind(&self) -> ListKind {
        self.guard.kind
    }

    fn size(&self) -> i32 {
        self.list.size()
    }

    fn has_next(&self) -> bool {
        self.it.has_next()
    }

    fn next(&self) -> X {
        (self.seen)(self.it.next().or_throw())
    }

    fn check(&self) {
        self.guard.check();
    }
}

/// `list.equals(other)` for two lists of any types.
pub(super) fn equal_walks<X: Object>(
    list: &(impl Walked<X> + ?Sized),
    other: &(impl Walked<X> + ?Sized),
) -> bool {
    let arrays = list.kind() == ListKind::Array && other.kind() == ListKind::Array;
    if arrays && list.size() != other.size() {
        return false;
    }
    while list.has_next() && other.has_next() {
        let (x, y) = (list.next(), other.next());
        let equal = match list.kind() {
            ListKind::Plain => x.equals(&y),
            _ => same_or_equal(&x, &y),
        };
        if !X::PLAIN {
            list.check();
            if arrays {
                other.check();
            }
        }
        if !equal {
            return false;
        }
    }
    !list.has_next() && !other.has_next()
}

/// A list whose elements are seen as values of the static type `Object`.
/// `equals` asks what an unmodifiable list is a view of.
pub(super) fn walk_objects<T: Object>(list: &Collection<T>, asked: bool) -> Box<dyn Walked<V>> {
    match list.0.viewed() {
        Some(list) if asked => walk_objects(&list, asked),
        _ => Box::new(Walk::new(list, |x: T| x.to_v())),
    }
}

/// How a list goes through its elements in `equals` and `hashCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListKind {
    /// By an iterator, with `equals` for every element.
    Plain,
    /// The same object is equal without asking it: `List.of`.
    Fixed,
    /// The same, and it looks for changes when it is done: an `ArrayList`.
    Array,
    /// The same, and it never looks for changes: a sublist of one.
    PartOfArray,
}

/// Sees that a list is changed by the `equals` or the `hashCode` of one of
/// its elements.
struct Guard<T: Object> {
    list: Option<List<T>>,
    kind: ListKind,
    changes: u32,
}

impl<T: Object> Guard<T> {
    fn new(c: &Collection<T>) -> Guard<T> {
        let list = c.0.clone().as_list();
        Guard {
            kind: list.as_ref().map_or(ListKind::Plain, |list| list.0.kind()),
            changes: list.as_ref().map_or(0, |list| list.0.changes()),
            list,
        }
    }

    fn check(&self) {
        let Some(list) = &self.list else { return };
        if list.0.changes() == self.changes {
            return;
        }
        match self.kind {
            ListKind::Array => throw(concurrent_modification()),
            ListKind::PartOfArray => unsupported("an element that changes the list it is in"),
            // The iterator sees it.
            ListKind::Plain | ListKind::Fixed => {}
        }
    }
}

fn hash_code<T: Object>(c: &Collection<T>) -> i32 {
    if let Some(c) = c.0.viewed() {
        return hash_code(&c);
    }
    match c.0.sort_of() {
        Sort::List => {
            let guard = Guard::new(c);
            hash::of_items(c.into_iter().map(|x| {
                let hash = x.hash_code();
                if !T::PLAIN {
                    guard.check();
                }
                hash
            }))
        }
        Sort::Set => c
            .any_order()
            .fold(0, |sum, x| sum.wrapping_add(x.hash_code())),
        Sort::Other => hash::identity(&c.0),
    }
}

/// `[a, b]`, where `(this Collection)` stands for the collection itself.
fn text<T: Object>(c: &Collection<T>) -> JString {
    let mut this = c.clone();
    while let Some(of) = this.0.told_by() {
        this = of;
    }
    let text = super::StringBuilder::from_text("[");
    for (i, x) in c.into_iter().enumerate() {
        if i > 0 {
            text.append(", ");
        }
        match super::object::is_held(&x, || this.erased()) {
            true => text.append("(this Collection)"),
            false => text.append(&x),
        };
    }
    text.append("]").to_jstring()
}
