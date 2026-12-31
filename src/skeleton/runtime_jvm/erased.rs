//! A collection, a map, an entry or an `Optional` that a value of the static type `Object`
//! holds: there the types of its elements are not known. `equals` compares
//! it with one of other types by the elements, as the JDK does, and a cast
//! this runtime cannot answer stops the program.

use std::any::Any;
use std::rc::Rc;

use super::collection::{Sort, Walked, equal, equal_walks, walk_objects};
use super::{
    Collection, Entry, HashMap, HashSet, Map, Object, Optional, V, enum_map, objects, unsupported,
};

/// What decides which others it can equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    List,
    Set,
    Map,
    Entry,
    /// An `Optional`, by its value: the program does not see which one it is.
    Optional,
    /// A collection that equals only itself.
    Other,
}

trait Held {
    fn family(&self) -> Family;
    fn class(&self) -> String;
    fn is_sorted(&self) -> bool;
    /// What the `equals` of an entry or an `Optional` asks of what it has.
    fn asks_for(&self) -> fn(&V, &V) -> bool {
        V::equals
    }
    fn size(&self) -> i32;
    /// The elements, the keys and the values, or the value.
    fn items(&self) -> Vec<(V, V)>;
    /// A list on the way through `equals`: the one that is `asked`, or the
    /// other.
    fn walk(&self, _asked: bool) -> Option<Box<dyn Walked<V>>> {
        None
    }
    /// `equals` and `==`; `None` when the elements have other types.
    fn equals(&self, other: &dyn Any) -> Option<bool>;
    fn same(&self, other: &dyn Any) -> Option<bool>;
    fn as_any(&self) -> &dyn Any;
    /// Where the object is; nowhere for an `Optional`.
    fn address(&self) -> *const ();
}

/// A collection, a map, an entry or an `Optional` with elements of any type.
pub struct Erased(Rc<dyn Held>);

impl Erased {
    pub(super) fn collection<T: Object>(c: Collection<T>) -> Option<Erased> {
        Some(Erased(Rc::new(c)))
    }

    pub(super) fn map<K: Object, V: Object>(map: Map<K, V>) -> Option<Erased> {
        Some(Erased(Rc::new(map)))
    }

    pub(super) fn entry<K: Object, V: Object>(entry: Entry<K, V>) -> Option<Erased> {
        Some(Erased(Rc::new(entry)))
    }

    pub(super) fn optional<T: Object>(o: Optional<T>) -> Option<Erased> {
        Some(Erased(Rc::new(o)))
    }

    pub(super) fn family(&self) -> Family {
        self.0.family()
    }

    pub(super) fn is_sorted(&self) -> bool {
        self.0.is_sorted()
    }

    pub(super) fn is_class(&self, names: &[&str]) -> bool {
        names.contains(&&*self.0.class())
    }

    /// It as a `Collection<T>` or a `Map<K, V>`, where Java's answer is yes:
    /// stops when its elements have another type.
    pub(super) fn give<C: Clone + 'static>(&self, wanted: &str) -> C {
        match self.0.as_any().downcast_ref::<C>() {
            Some(c) => c.clone(),
            None => self.cannot_give(wanted),
        }
    }

    pub(super) fn cannot_give(&self, wanted: &str) -> ! {
        let class = self.0.class();
        unsupported(&format!(
            "a {class} held as an Object and asked for as a {wanted} of another Rust type"
        ))
    }

    pub(super) fn address(&self) -> *const () {
        self.0.address()
    }

    pub(super) fn size(&self) -> i32 {
        self.0.size()
    }

    /// The elements, or the keys and the values.
    pub(super) fn items(&self) -> Vec<(V, V)> {
        self.0.items()
    }

    /// `a == b`.
    pub(super) fn same(&self, other: &Erased) -> bool {
        self.0.same(other.0.as_any()).unwrap_or(false)
    }

    /// `a.equals(b)`.
    pub(super) fn equals(&self, other: &Erased) -> bool {
        if let Some(equal) = self.0.equals(other.0.as_any()) {
            return equal;
        }
        let (a, b) = (&self.0, &other.0);
        if a.family() != b.family() || a.family() == Family::Other {
            return false;
        }
        if let (Some(list), Some(other)) = (a.walk(true), b.walk(false)) {
            return equal_walks::<V>(&*list, &*other);
        }
        if b.size() != a.size() {
            return false;
        }
        if matches!(a.family(), Family::Entry | Family::Optional) {
            let (a, b) = (a.items(), b.items());
            let (mut pairs, equal) = (a.iter().zip(&b), self.0.asks_for());
            return pairs.all(|(x, y)| equal(&x.0, &y.0) && equal(&x.1, &y.1));
        }
        // The one that is asked for the elements of the other. A sorted one
        // compares them, which may differ from what they are equal to.
        let (asked, from) = match a.family() {
            Family::Map => (b, a),
            _ => (a, b),
        };
        if asked.is_sorted() && asked.size() > 0 {
            let class = asked.class();
            unsupported(&format!("equals of a {class} and one of another type"));
        }
        let mut items = from.items().into_iter();
        if a.family() == Family::Set {
            let set = HashSet::new();
            for (x, _) in asked.items() {
                set.add(x);
            }
            return items.all(|(x, _)| set.contains(&x));
        }
        let map = |items: Vec<(V, V)>| {
            let map = HashMap::new();
            for (key, value) in items {
                map.put(key, value);
            }
            map
        };
        let theirs = map(asked.items());
        if a.class() == enum_map::CLASS && b.class() == enum_map::CLASS {
            let ours = map(from.items());
            let equal = |(key, x)| enum_map::equal_at(ours.get(&key).as_ref(), Some(&x));
            return asked.items().into_iter().all(equal)
                && items.all(|(key, _)| theirs.contains_key(&key));
        }
        items.all(|(key, value)| theirs.get(&key).is_some_and(|x| value.equals(&x)))
    }
}

impl<T: Object> Held for Collection<T> {
    fn family(&self) -> Family {
        match self.0.sort_of() {
            Sort::List => Family::List,
            Sort::Set => Family::Set,
            Sort::Other => Family::Other,
        }
    }

    fn class(&self) -> String {
        self.0.class_name().to_string()
    }

    fn is_sorted(&self) -> bool {
        self.0.clone().order().is_some()
    }

    fn size(&self) -> i32 {
        self.0.size()
    }

    fn items(&self) -> Vec<(V, V)> {
        self.any_order().map(|x| (x.to_v(), V::Null)).collect()
    }

    fn walk(&self, asked: bool) -> Option<Box<dyn Walked<V>>> {
        (self.0.sort_of() == Sort::List).then(|| walk_objects(self, asked))
    }

    fn equals(&self, other: &dyn Any) -> Option<bool> {
        Some(equal(self, other.downcast_ref()?))
    }

    fn same(&self, other: &dyn Any) -> Option<bool> {
        Some(Collection::same(self, other.downcast_ref()?))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn address(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }
}

impl<K: Object, W: Object> Held for Map<K, W> {
    fn family(&self) -> Family {
        Family::Map
    }

    fn class(&self) -> String {
        self.0.class_name().to_string()
    }

    fn is_sorted(&self) -> bool {
        self.0.order().is_some()
    }

    fn size(&self) -> i32 {
        self.0.size()
    }

    fn items(&self) -> Vec<(V, V)> {
        let pairs = self.any_order();
        pairs
            .map(|pair| (pair.key().to_v(), pair.value().to_v()))
            .collect()
    }

    fn equals(&self, other: &dyn Any) -> Option<bool> {
        Some(Object::equals(self, other.downcast_ref()?))
    }

    fn same(&self, other: &dyn Any) -> Option<bool> {
        Some(Map::same(self, other.downcast_ref()?))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn address(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }
}

impl<K: Object, W: Object> Held for Entry<K, W> {
    fn family(&self) -> Family {
        Family::Entry
    }

    fn class(&self) -> String {
        self.class_name().to_string()
    }

    fn is_sorted(&self) -> bool {
        false
    }

    fn asks_for(&self) -> fn(&V, &V) -> bool {
        Entry::asks_for(self)
    }

    fn size(&self) -> i32 {
        1
    }

    fn items(&self) -> Vec<(V, V)> {
        vec![(self.get_key().to_v(), self.get_value().to_v())]
    }

    fn equals(&self, other: &dyn Any) -> Option<bool> {
        Some(Object::equals(self, other.downcast_ref()?))
    }

    fn same(&self, other: &dyn Any) -> Option<bool> {
        Some(Entry::same(self, other.downcast_ref()?))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn address(&self) -> *const () {
        self.data_address()
    }
}

impl<T: Object> Held for Optional<T> {
    fn family(&self) -> Family {
        Family::Optional
    }

    fn class(&self) -> String {
        self.class_name().to_string()
    }

    fn is_sorted(&self) -> bool {
        false
    }

    fn asks_for(&self) -> fn(&V, &V) -> bool {
        objects::equals
    }

    fn size(&self) -> i32 {
        1
    }

    fn items(&self) -> Vec<(V, V)> {
        vec![(self.clone().into_option().to_v(), V::Null)]
    }

    fn equals(&self, other: &dyn Any) -> Option<bool> {
        Some(Object::equals(self, other.downcast_ref()?))
    }

    fn same(&self, other: &dyn Any) -> Option<bool> {
        Some(Object::same(self, other.downcast_ref()?))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn address(&self) -> *const () {
        std::ptr::null()
    }
}
