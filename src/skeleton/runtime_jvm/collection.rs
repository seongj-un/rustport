//! `java.util.Collection`: what all collections can do.

use std::rc::Rc;

use super::exceptions::unsupported_operation;
use super::map::{View, holds};
use super::{Comparator, Iterator, JString, List, Object, OrThrow, Throwable, hash};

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
pub(super) trait CollectionOps<T: Object> {
    fn class_name(&self) -> &'static str;

    fn sort_of(&self) -> Sort {
        Sort::Other
    }

    /// The order of a sorted set or a priority queue: `None` in it is the
    /// natural one.
    fn order(self: Rc<Self>) -> Option<Option<Comparator<T>>> {
        None
    }

    /// Whether the JDK has only one object of this class and content, as
    /// `List.of()`.
    fn is_shared(&self) -> bool {
        false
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

    /// The set whose `equals` an unmodifiable view of a set asks.
    fn viewed(&self) -> Option<Collection<T>> {
        None
    }

    /// Whether `equals` is `false` where `contains` throws a
    /// `NullPointerException` or a `ClassCastException`.
    fn equals_all(&self) -> bool {
        true
    }

    fn iterator(self: Rc<Self>) -> Iterator<T>;

    fn to_vec(self: Rc<Self>) -> Vec<T> {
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
                self.0.size() == 0
            }

            /// `c.contains(x)`.
            pub fn contains(&self, x: &T) -> bool {
                self.0.clone().contains(x)
            }

            /// `c.containsAll(other)`.
            pub fn contains_all(&self, other: &impl super::ToCollection<T>) -> bool {
                let mut others = other.to_collection().any_order();
                others.all(|x| self.contains(&x))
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

            /// `c == other`: the same collection.
            pub fn same(&self, other: &$handle<T>) -> bool {
                let (a, b) = (&self.0, &other.0);
                std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b))
                    || a.is_shared() && b.is_shared() && a.class_name() == b.class_name()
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
/// The first field is the other one.
macro_rules! wider_handle {
    ($handle:ident => $wider:ident) => {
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
        }

        impl<T: Object> std::fmt::Debug for $handle<T> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Debug::fmt(&self.0, f)
            }
        }
    };
}
pub(super) use wider_handle;

macro_rules! object_of_collection {
    ($($handle:ident),*) => {$(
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
        }
    )*};
}

object_of_collection!(List, Set, Collection, Queue, Deque);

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

fn equal<T: Object>(a: &Collection<T>, b: &Collection<T>) -> bool {
    if a.same(b) {
        return true;
    }
    if let Some(a) = a.0.viewed() {
        return equal(&a, b);
    }
    match (a.0.sort_of(), b.0.sort_of()) {
        (Sort::List, Sort::List) => {
            let (a, b) = (a.iterator(), b.iterator());
            while a.has_next() && b.has_next() {
                if !a.next().or_throw().equals(&b.next().or_throw()) {
                    return false;
                }
            }
            !a.has_next() && !b.has_next()
        }
        (Sort::Set, Sort::Set) if a.size() != b.size() => false,
        (Sort::Set, Sort::Set) if a.0.equals_all() => holds(|| a.contains_all(b)),
        (Sort::Set, Sort::Set) => a.contains_all(b),
        _ => false,
    }
}

fn hash_code<T: Object>(c: &Collection<T>) -> i32 {
    match c.0.sort_of() {
        Sort::List => hash::of_items(c.into_iter().map(|x| x.hash_code())),
        Sort::Set => c
            .any_order()
            .fold(0, |sum, x| sum.wrapping_add(x.hash_code())),
        Sort::Other => hash::identity(&c.0),
    }
}

/// `[a, b]`.
fn text<T: Object>(c: &Collection<T>) -> JString {
    let text = super::StringBuilder::from_text("[");
    for (i, x) in c.into_iter().enumerate() {
        if i > 0 {
            text.append(", ");
        }
        text.append(&x);
    }
    text.append("]").to_jstring()
}
