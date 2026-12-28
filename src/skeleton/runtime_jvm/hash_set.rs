//! `java.util.HashSet` and `LinkedHashSet`.

use super::{Object, Set, Throwable, ToCollection};

/// Makes a `Set<T>` in the JDK's order of hash codes: `HashSet::new()`.
pub struct HashSet;

#[allow(clippy::new_ret_no_self)]
impl HashSet {
    /// `new HashSet<>()`.
    pub fn new<T: Object>() -> Set<T> {
        todo!()
    }

    /// `new HashSet<>(capacity)`: `IllegalArgumentException` for a negative
    /// one. The order depends on it.
    pub fn with_capacity<T: Object>(_capacity: i32) -> Result<Set<T>, Throwable> {
        todo!()
    }

    /// `new HashSet<>(capacity, loadFactor)`.
    pub fn with_load_factor<T: Object>(
        _capacity: i32,
        _load_factor: f32,
    ) -> Result<Set<T>, Throwable> {
        todo!()
    }

    /// `new HashSet<>(c)`.
    pub fn from<T: Object>(_c: &impl ToCollection<T>) -> Set<T> {
        todo!()
    }
}

/// Makes a `Set<T>` in the order its elements came:
/// `LinkedHashSet::new()`.
pub struct LinkedHashSet;

#[allow(clippy::new_ret_no_self)]
impl LinkedHashSet {
    /// `new LinkedHashSet<>()`.
    pub fn new<T: Object>() -> Set<T> {
        todo!()
    }

    /// `new LinkedHashSet<>(capacity)`: `IllegalArgumentException` for a
    /// negative one.
    pub fn with_capacity<T: Object>(_capacity: i32) -> Result<Set<T>, Throwable> {
        todo!()
    }

    /// `new LinkedHashSet<>(c)`.
    pub fn from<T: Object>(_c: &impl ToCollection<T>) -> Set<T> {
        todo!()
    }
}
