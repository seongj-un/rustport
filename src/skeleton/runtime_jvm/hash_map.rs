//! `java.util.HashMap` and `LinkedHashMap`.

use super::{Map, Object, Throwable};

/// Makes a `Map<K, V>` in the JDK's order of hash codes: `HashMap::new()`.
pub struct HashMap;

#[allow(clippy::new_ret_no_self)]
impl HashMap {
    /// `new HashMap<>()`.
    pub fn new<K: Object, V: Object>() -> Map<K, V> {
        todo!()
    }

    /// `new HashMap<>(capacity)`: `IllegalArgumentException` for a negative
    /// one. The order depends on it.
    pub fn with_capacity<K: Object, V: Object>(_capacity: i32) -> Result<Map<K, V>, Throwable> {
        todo!()
    }

    /// `new HashMap<>(capacity, loadFactor)`.
    pub fn with_load_factor<K: Object, V: Object>(
        _capacity: i32,
        _load_factor: f32,
    ) -> Result<Map<K, V>, Throwable> {
        todo!()
    }

    /// `new HashMap<>(map)`.
    pub fn from<K: Object, V: Object>(_map: &Map<K, V>) -> Map<K, V> {
        todo!()
    }
}

/// Makes a `Map<K, V>` in the order its keys came: `LinkedHashMap::new()`.
pub struct LinkedHashMap;

#[allow(clippy::new_ret_no_self)]
impl LinkedHashMap {
    /// `new LinkedHashMap<>()`.
    pub fn new<K: Object, V: Object>() -> Map<K, V> {
        todo!()
    }

    /// `new LinkedHashMap<>(capacity)`: `IllegalArgumentException` for a
    /// negative one.
    pub fn with_capacity<K: Object, V: Object>(_capacity: i32) -> Result<Map<K, V>, Throwable> {
        todo!()
    }

    /// `new LinkedHashMap<>(capacity, loadFactor)`.
    pub fn with_load_factor<K: Object, V: Object>(
        _capacity: i32,
        _load_factor: f32,
    ) -> Result<Map<K, V>, Throwable> {
        todo!()
    }

    /// `new LinkedHashMap<>(capacity, loadFactor, byAccess)`: with `true` an
    /// entry goes to the end whenever it is used.
    pub fn with_access_order<K: Object, V: Object>(
        _capacity: i32,
        _load_factor: f32,
        _by_access: bool,
    ) -> Result<Map<K, V>, Throwable> {
        todo!()
    }

    /// `new LinkedHashMap<>(map)`.
    pub fn from<K: Object, V: Object>(_map: &Map<K, V>) -> Map<K, V> {
        todo!()
    }
}
