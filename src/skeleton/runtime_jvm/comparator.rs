//! `java.util.Comparator`.

use std::fmt;
use std::rc::Rc;

use super::enums::NO_ENUM;
use super::exceptions::{class_cast, null_pointer_message};
use super::{JString, Object, OrThrow, Throwable, hash, identity_text, throw};

/// A `Comparator<T>`. What its closures throw is thrown where it is used.
/// One that `reversed` made knows which one it turns round.
#[derive(Clone)]
pub struct Comparator<T>(Rc<Compare<T>>, Order, Option<Rc<Compare<T>>>);

type Compare<T> = dyn Fn(&T, &T) -> i32;

/// The two comparators there is one of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Natural,
    Reverse,
    Other,
}

/// `a.compareTo(b)` in the JDK's own code, which has a variable or call
/// named `receiver` for `a`.
pub(super) fn natural<T: Object>(a: &T, b: &T, receiver: &str) -> i32 {
    if let Some(order) = a.compare_to(b) {
        return order;
    }
    if a.is_null() {
        let call = "Cannot invoke \"java.lang.Comparable.compareTo(Object)\"";
        throw(null_pointer_message(
            &[call, " because ", receiver, " is null"].concat(),
        ));
    }
    if b.is_null() {
        match a.compared_to_null() {
            "" => super::unsupported(&["compareTo(null) of a ", a.class_name()].concat()),
            message => throw(null_pointer_message(message)),
        }
    }
    // The object is of another class, or of one that is not `Comparable`.
    let comparable = a.compare_to(a).is_some();
    throw(if a.compared_to_null() == NO_ENUM {
        Throwable::without_message("java.lang.ClassCastException")
    } else if comparable {
        class_cast(b.class_name(), a.class_name())
    } else {
        class_cast(a.class_name(), "java.lang.Comparable")
    })
}

impl<T: Object> Comparator<T> {
    /// `(a, b) -> ..`: `Comparator::new(|a, b| Ok(a.x() - b.x()))`.
    pub fn new(compare: impl Fn(T, T) -> Result<i32, Throwable> + 'static) -> Comparator<T> {
        Comparator::of(move |a: &T, b: &T| compare(a.clone(), b.clone()).or_throw())
    }

    fn of(compare: impl Fn(&T, &T) -> i32 + 'static) -> Comparator<T> {
        Comparator(Rc::new(compare), Order::Other, None)
    }

    /// Whether it is `Comparator.naturalOrder()`.
    pub(super) fn is_natural(&self) -> bool {
        self.1 == Order::Natural
    }

    /// `c.compare(a, b)`.
    pub fn compare(&self, a: &T, b: &T) -> i32 {
        (self.0)(a, b)
    }

    /// `Comparator.comparing(key)`: `Comparator::comparing(|p: Person|
    /// Ok(p.name()))`.
    pub fn comparing<K: Object>(
        key: impl Fn(T) -> Result<K, Throwable> + 'static,
    ) -> Comparator<T> {
        let key = move |x: &T| key(x.clone()).or_throw();
        let name = "the return value of \"java.util.function.Function.apply(Object)\"";
        Comparator::of(move |a, b| natural(&key(a), &key(b), name))
    }

    /// `Comparator.comparing(key, by)`.
    pub fn comparing_with<K: Object>(
        key: impl Fn(T) -> Result<K, Throwable> + 'static,
        by: &Comparator<K>,
    ) -> Comparator<T> {
        let key = move |x: &T| key(x.clone()).or_throw();
        let by = by.clone();
        Comparator::of(move |a, b| by.compare(&key(a), &key(b)))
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
        let compare = |a: &T, b: &T| natural(a, b, "\"c1\"");
        Comparator(Rc::new(compare), Order::Natural, None)
    }

    /// `Comparator.reverseOrder()`, `Collections.reverseOrder()`.
    pub fn reverse_order() -> Comparator<T> {
        let compare = |a: &T, b: &T| natural(b, a, "\"c2\"");
        Comparator(Rc::new(compare), Order::Reverse, None)
    }

    /// `c.reversed()`, `Collections.reverseOrder(c)`.
    pub fn reversed(&self) -> Comparator<T> {
        match (self.1, &self.2) {
            (Order::Natural, _) => Comparator::reverse_order(),
            (Order::Reverse, _) => Comparator::natural_order(),
            (_, Some(of)) => Comparator(of.clone(), Order::Other, None),
            _ => {
                let (of, by) = (Some(self.0.clone()), self.clone());
                Comparator(Rc::new(move |a, b| by.compare(b, a)), Order::Other, of)
            }
        }
    }

    /// `c.thenComparing(other)`.
    pub fn then_comparing(&self, other: &Comparator<T>) -> Comparator<T> {
        let (first, second) = (self.clone(), other.clone());
        Comparator::of(move |a, b| match first.compare(a, b) {
            0 => second.compare(a, b),
            order => order,
        })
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
            || self.1 == other.1 && self.1 != Order::Other
    }
}

impl<T: Object> Comparator<Option<T>> {
    /// `Comparator.nullsFirst(by)`.
    pub fn nulls_first(by: &Comparator<T>) -> Comparator<Option<T>> {
        nulls(-1, by)
    }

    /// `Comparator.nullsLast(by)`.
    pub fn nulls_last(by: &Comparator<T>) -> Comparator<Option<T>> {
        nulls(1, by)
    }
}

/// `null` against anything else gives `order`.
fn nulls<T: Object>(order: i32, by: &Comparator<T>) -> Comparator<Option<T>> {
    let by = by.clone();
    Comparator::of(move |a: &Option<T>, b: &Option<T>| match (a, b) {
        (Some(a), Some(b)) => by.compare(a, b),
        (None, None) => 0,
        (None, _) => order,
        (_, None) => -order,
    })
}

/// A comparator equals only itself, or another that turns round the same one.
impl<T: Object> Object for Comparator<T> {
    fn class_name(&self) -> &str {
        "a comparator"
    }

    fn equals(&self, other: &Comparator<T>) -> bool {
        match (&self.2, &other.2) {
            (Some(a), Some(b)) => std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b)),
            _ => self.same(other),
        }
    }

    fn hash_code(&self) -> i32 {
        match &self.2 {
            Some(of) => hash::identity(of) ^ i32::MIN,
            None => hash::identity(&self.0),
        }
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
