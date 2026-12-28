//! `java.util.HashSet` and `LinkedHashSet`.

use std::rc::Rc;

use super::hash_table::{HashTable, Order};
use super::set::SetOf;
use super::{Object, Set, Throwable, ToCollection};

/// Makes a `Set<T>` in the JDK's order of hash codes: `HashSet::new()`.
pub struct HashSet;

#[allow(clippy::new_ret_no_self)]
impl HashSet {
    /// `new HashSet<>()`.
    pub fn new<T: Object>() -> Set<T> {
        hash_set(HashTable::new(Order::Bins))
    }

    /// `new HashSet<>(capacity)`: `IllegalArgumentException` for a negative
    /// one. The order depends on it.
    pub fn with_capacity<T: Object>(capacity: i32) -> Result<Set<T>, Throwable> {
        HashSet::with_load_factor(capacity, 0.75)
    }

    /// `new HashSet<>(capacity, loadFactor)`.
    pub fn with_load_factor<T: Object>(
        capacity: i32,
        load_factor: f32,
    ) -> Result<Set<T>, Throwable> {
        HashTable::with_load_factor(Order::Bins, capacity, load_factor).map(hash_set)
    }

    /// `new HashSet<>(c)`.
    pub fn from<T: Object>(c: &impl ToCollection<T>) -> Set<T> {
        copy(Order::Bins, c)
    }
}

/// Makes a `Set<T>` in the order its elements came:
/// `LinkedHashSet::new()`.
pub struct LinkedHashSet;

#[allow(clippy::new_ret_no_self)]
impl LinkedHashSet {
    /// `new LinkedHashSet<>()`.
    pub fn new<T: Object>() -> Set<T> {
        hash_set(HashTable::new(Order::Came))
    }

    /// `new LinkedHashSet<>(capacity)`: `IllegalArgumentException` for a
    /// negative one.
    pub fn with_capacity<T: Object>(capacity: i32) -> Result<Set<T>, Throwable> {
        HashTable::with_load_factor(Order::Came, capacity, 0.75).map(hash_set)
    }

    /// `new LinkedHashSet<>(c)`.
    pub fn from<T: Object>(c: &impl ToCollection<T>) -> Set<T> {
        copy(Order::Came, c)
    }
}

fn hash_set<T: Object>(table: HashTable<T, ()>) -> Set<T> {
    let class = match table.order {
        Order::Bins => "java.util.HashSet",
        _ => "java.util.LinkedHashSet",
    };
    Set(Rc::new(SetOf::new(class, Rc::new(table))))
}

fn copy<T: Object>(order: Order, c: &impl ToCollection<T>) -> Set<T> {
    let set = hash_set(HashTable::for_elements(order, c.to_collection().size()));
    set.add_all(c);
    set
}
