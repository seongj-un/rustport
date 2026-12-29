//! `hashCode()` of the JDK's own classes, and what it is made of.

use std::cell::Cell;
use std::rc::Rc;

use super::{Object, V, double};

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

/// `Objects.hash(a, b, ...)`, which is `jvm::hash!(a, b)`.
pub fn of_values(values: &[V]) -> i32 {
    of_items(values.iter().map(Object::hash_code))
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

thread_local! {
    /// Whether a hash code that changes from run to run was made since this
    /// was last set to `false`.
    static VARIES: Cell<bool> = const { Cell::new(false) };
}

/// Marks a hash code as one that changes from run to run.
pub(super) fn varying(hash: i32) -> i32 {
    VARIES.set(true);
    hash
}

/// `Object.hashCode()` of a class that does not define one. In Java it
/// changes from run to run, and whatever has one in its own hash code does
/// too. As a key such an object is found as any other, but walking over two
/// or more of them in a `HashMap` or `HashSet` stops the program.
pub fn identity<T: ?Sized>(object: &Rc<T>) -> i32 {
    varying((Rc::as_ptr(object).cast::<()>() as usize >> 4) as i32)
}

/// The hash code of a key, and whether it changes from run to run.
pub(super) fn of_key<K: Object>(key: &K) -> (i32, bool) {
    if K::PLAIN {
        return (key.hash_code(), false);
    }
    // The key's own code may use other maps on the way.
    let before = VARIES.replace(false);
    let hash = key.hash_code();
    (hash, VARIES.replace(before))
}
