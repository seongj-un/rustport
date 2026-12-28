//! `hashCode()` of the JDK's own classes, and what a key of a `HashMap` or
//! `HashSet` gives.

use std::cmp::Ordering;

use super::{JString, V, double, float};

/// `Boolean.hashCode(b)`.
pub fn of_bool(b: bool) -> i32 {
    if b { 1231 } else { 1237 }
}

/// `Long.hashCode(i)`: the two halves mixed.
pub fn of_long(i: i64) -> i32 {
    (i ^ super::ushr(i, 32)) as i32
}

/// `Double.hashCode(x)`.
pub fn of_double(x: f64) -> i32 {
    of_long(double::double_to_long_bits(x))
}

/// `Objects.hash(a, b, ...)`, `Arrays.hashCode(array)`:
/// `hash::of_values(&[jvm::v(&a), jvm::v(&b)])`.
pub fn of_values(values: &[V]) -> i32 {
    of_items(values.iter().map(V::hash_code))
}

/// `list.hashCode()`, from the hash codes of its elements in order.
pub fn of_items(hashes: impl IntoIterator<Item = i32>) -> i32 {
    hashes.into_iter().fold(1, mix)
}

/// The `hashCode()` a record gets when it writes none, from the hash codes
/// of its components in order.
pub fn of_record(hashes: impl IntoIterator<Item = i32>) -> i32 {
    hashes.into_iter().fold(0, mix)
}

/// `entry.hashCode()` of a `Map.Entry`, from those of its key and value. A
/// map's is the wrapping sum of its entries', a set's that of its elements'.
pub fn of_entry(key: i32, value: i32) -> i32 {
    key ^ value
}

fn mix(hash: i32, next: i32) -> i32 {
    hash.wrapping_mul(31).wrapping_add(next)
}

/// A key of a `HashMap` or an element of a `HashSet`: what decides where it
/// is found and in which order the table is walked. `None` is the key
/// `null`. A converted class that writes `equals` and `hashCode`, and every
/// record, implements it.
pub trait Key {
    /// `Objects.hashCode(key)`.
    fn hash_code(&self) -> i32;

    /// `Objects.equals(key, other)`.
    fn equals(&self, other: &Self) -> bool;

    /// `key.compareTo(other)` for a class that is `Comparable` to itself,
    /// `None` for the others. A `HashMap` asks for it when many keys fall
    /// into one place, and it shows in the order of the map.
    fn order(&self, _other: &Self) -> Option<Ordering> {
        None
    }

    /// Whether the hash code changes from run to run, as for an enum or a
    /// class without its own `hashCode()`. Such a key is found as any other,
    /// but walking over two or more of them stops the program.
    fn varies(&self) -> bool {
        false
    }
}

macro_rules! key {
    ($($t:ty: $hash:expr, $order:expr;)*) => {$(
        impl Key for $t {
            fn hash_code(&self) -> i32 {
                let hash: fn(&$t) -> i32 = $hash;
                hash(self)
            }

            fn equals(&self, other: &$t) -> bool {
                self.order(other) == Some(Ordering::Equal)
            }

            fn order(&self, other: &$t) -> Option<Ordering> {
                let order: fn(&$t, &$t) -> Ordering = $order;
                Some(order(self, other))
            }
        }
    )*};
}

key! {
    bool: |b| of_bool(*b), Ord::cmp;
    i8: |i| (*i).into(), Ord::cmp;
    i16: |i| (*i).into(), Ord::cmp;
    u16: |c| (*c).into(), Ord::cmp;
    i32: |i| *i, Ord::cmp;
    i64: |i| of_long(*i), Ord::cmp;
    // `-0.0` is before `0.0`, and `NaN` is after all and equals itself.
    f32: |x| float::float_to_int_bits(*x), |a, b| float::compare(*a, *b).cmp(&0);
    f64: |x| of_double(*x), |a, b| double::compare(*a, *b).cmp(&0);
    JString: JString::hash_code, Ord::cmp;
}

impl<K: Key> Key for Option<K> {
    fn hash_code(&self) -> i32 {
        self.as_ref().map_or(0, Key::hash_code)
    }

    fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Some(a), Some(b)) => a.equals(b),
            (None, None) => true,
            _ => false,
        }
    }

    fn order(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Some(a), Some(b)) => a.order(b),
            _ => Some(self.is_some().cmp(&other.is_some())),
        }
    }

    fn varies(&self) -> bool {
        self.as_ref().is_some_and(Key::varies)
    }
}

/// A `List` as a key.
impl<K: Key> Key for Vec<K> {
    fn hash_code(&self) -> i32 {
        of_items(self.iter().map(Key::hash_code))
    }

    fn equals(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().zip(other).all(|(a, b)| a.equals(b))
    }

    fn varies(&self) -> bool {
        self.iter().any(Key::varies)
    }
}
