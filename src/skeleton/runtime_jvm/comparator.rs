//! `java.util.Comparator`.

use std::fmt;
use std::rc::Rc;

use super::{JString, Object, Throwable, hash, identity_text};

/// A `Comparator<T>`. What its closures throw is thrown where it is used.
#[derive(Clone)]
pub struct Comparator<T>(Rc<Compare<T>>);

type Compare<T> = dyn Fn(&T, &T) -> i32;

impl<T: Object> Comparator<T> {
    /// `(a, b) -> ..`: `Comparator::new(|a, b| Ok(a.x() - b.x()))`.
    pub fn new(_compare: impl Fn(T, T) -> Result<i32, Throwable> + 'static) -> Comparator<T> {
        todo!()
    }

    /// `c.compare(a, b)`.
    pub fn compare(&self, a: &T, b: &T) -> i32 {
        (self.0)(a, b)
    }

    /// `Comparator.comparing(key)`: `Comparator::comparing(|p: Person|
    /// Ok(p.name()))`.
    pub fn comparing<K: Object>(
        _key: impl Fn(T) -> Result<K, Throwable> + 'static,
    ) -> Comparator<T> {
        todo!()
    }

    /// `Comparator.comparing(key, by)`.
    pub fn comparing_with<K: Object>(
        _key: impl Fn(T) -> Result<K, Throwable> + 'static,
        _by: &Comparator<K>,
    ) -> Comparator<T> {
        todo!()
    }

    /// `Comparator.comparingInt(key)`.
    pub fn comparing_int(key: impl Fn(T) -> Result<i32, Throwable> + 'static) -> Comparator<T> {
        Comparator::comparing(key)
    }

    /// `Comparator.comparingLong(key)`.
    pub fn comparing_long(key: impl Fn(T) -> Result<i64, Throwable> + 'static) -> Comparator<T> {
        Comparator::comparing(key)
    }

    /// `Comparator.comparingDouble(key)`.
    pub fn comparing_double(key: impl Fn(T) -> Result<f64, Throwable> + 'static) -> Comparator<T> {
        Comparator::comparing(key)
    }

    /// `Comparator.naturalOrder()`: `ClassCastException` for a class that is
    /// not `Comparable`, `NullPointerException` for `null`.
    pub fn natural_order() -> Comparator<T> {
        todo!()
    }

    /// `Comparator.reverseOrder()`, `Collections.reverseOrder()`.
    pub fn reverse_order() -> Comparator<T> {
        Comparator::natural_order().reversed()
    }

    /// `c.reversed()`, `Collections.reverseOrder(c)`.
    pub fn reversed(&self) -> Comparator<T> {
        todo!()
    }

    /// `c.thenComparing(other)`.
    pub fn then_comparing(&self, _other: &Comparator<T>) -> Comparator<T> {
        todo!()
    }

    /// `c.thenComparing(key)`.
    pub fn then_comparing_key<K: Object>(
        &self,
        key: impl Fn(T) -> Result<K, Throwable> + 'static,
    ) -> Comparator<T> {
        self.then_comparing(&Comparator::comparing(key))
    }

    /// `c.thenComparing(key, by)`.
    pub fn then_comparing_key_with<K: Object>(
        &self,
        key: impl Fn(T) -> Result<K, Throwable> + 'static,
        by: &Comparator<K>,
    ) -> Comparator<T> {
        self.then_comparing(&Comparator::comparing_with(key, by))
    }

    /// `c.thenComparingInt(key)`.
    pub fn then_comparing_int(
        &self,
        key: impl Fn(T) -> Result<i32, Throwable> + 'static,
    ) -> Comparator<T> {
        self.then_comparing_key(key)
    }

    /// `c.thenComparingLong(key)`.
    pub fn then_comparing_long(
        &self,
        key: impl Fn(T) -> Result<i64, Throwable> + 'static,
    ) -> Comparator<T> {
        self.then_comparing_key(key)
    }

    /// `c.thenComparingDouble(key)`.
    pub fn then_comparing_double(
        &self,
        key: impl Fn(T) -> Result<f64, Throwable> + 'static,
    ) -> Comparator<T> {
        self.then_comparing_key(key)
    }

    /// `c == other`: the same comparator.
    pub fn same(&self, other: &Comparator<T>) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }
}

impl<T: Object> Comparator<Option<T>> {
    /// `Comparator.nullsFirst(by)`.
    pub fn nulls_first(_by: &Comparator<T>) -> Comparator<Option<T>> {
        todo!()
    }

    /// `Comparator.nullsLast(by)`.
    pub fn nulls_last(_by: &Comparator<T>) -> Comparator<Option<T>> {
        todo!()
    }
}

/// A comparator equals only itself.
impl<T: Object> Object for Comparator<T> {
    fn class_name(&self) -> &str {
        "a comparator"
    }

    fn equals(&self, other: &Comparator<T>) -> bool {
        self.same(other)
    }

    fn hash_code(&self) -> i32 {
        hash::identity(&self.0)
    }

    fn to_jstring(&self) -> JString {
        identity_text(self.class_name())
    }

    fn same(&self, other: &Comparator<T>) -> bool {
        self.same(other)
    }
}

impl<T> fmt::Debug for Comparator<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Comparator")
    }
}
