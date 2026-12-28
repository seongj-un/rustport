//! `java.util.Arrays`.

use super::array::Initial;
use super::{Array, Comparator, JString, List, Object, Throwable};

/// `Arrays.asList(a)`: a list of the array's places. `set` changes the
/// array, `add` and `remove` are not supported.
pub fn as_list<T: Object>(_a: &Array<T>) -> List<T> {
    todo!()
}

/// `Arrays.sort(a)`: in natural order, stable for objects.
pub fn sort<T: Object>(_a: &Array<T>) {
    todo!()
}

/// `Arrays.sort(a, from, to)`.
pub fn sort_range<T: Object>(_a: &Array<T>, _from: i32, _to: i32) -> Result<(), Throwable> {
    todo!()
}

/// `Arrays.sort(a, by)`: stable, as [`List::sort`].
pub fn sort_with<T: Object>(_a: &Array<T>, _by: &Comparator<T>) {
    todo!()
}

/// `Arrays.toString(a)`: `[1, 2]`.
pub fn to_string<T: Object>(_a: &Array<T>) -> JString {
    todo!()
}

/// `Arrays.deepToString(a)` for an array of arrays: `[[1, 2], [3]]`.
pub fn deep_to_string<T: Deep>(_a: &Array<T>) -> JString {
    todo!()
}

/// `Arrays.fill(a, x)`.
pub fn fill<T: Object>(_a: &Array<T>, _x: T) {
    todo!()
}

/// `Arrays.fill(a, from, to, x)`.
pub fn fill_range<T: Object>(_a: &Array<T>, _from: i32, _to: i32, _x: T) -> Result<(), Throwable> {
    todo!()
}

/// `Arrays.copyOf(a, length)`: cut, or filled up with 0 or `null`.
pub fn copy_of<T: Object + Initial>(_a: &Array<T>, _length: i32) -> Result<Array<T>, Throwable> {
    todo!()
}

/// `Arrays.copyOfRange(a, from, to)`: a `to` past the end fills up.
pub fn copy_of_range<T: Object + Initial>(
    _a: &Array<T>,
    _from: i32,
    _to: i32,
) -> Result<Array<T>, Throwable> {
    todo!()
}

/// `Arrays.equals(a, b)`: the same elements.
pub fn equals<T: Object>(_a: &Array<T>, _b: &Array<T>) -> bool {
    todo!()
}

/// `Arrays.deepEquals(a, b)` for arrays of arrays.
pub fn deep_equals<T: Deep>(_a: &Array<T>, _b: &Array<T>) -> bool {
    todo!()
}

/// `Arrays.hashCode(a)`.
pub fn hash_code<T: Object>(_a: &Array<T>) -> i32 {
    todo!()
}

/// `Arrays.setAll(a, make)`: `arrays::set_all(&a, |i| Ok(i * i))?`.
pub fn set_all<T: Object>(
    _a: &Array<T>,
    _make: impl FnMut(i32) -> Result<T, Throwable>,
) -> Result<(), Throwable> {
    todo!()
}

/// `Arrays.binarySearch(a, x)` in a sorted array: where `x` is, or `-(where
/// it belongs) - 1`.
pub fn binary_search<T: Object>(_a: &Array<T>, _x: &T) -> i32 {
    todo!()
}

/// An element of an array for [`deep_to_string`] and [`deep_equals`]: an
/// array, whose elements count, or any other value.
pub trait Deep: Object {
    #[doc(hidden)]
    fn deep_text(&self) -> JString {
        self.to_jstring()
    }

    #[doc(hidden)]
    fn deep_equal(&self, other: &Self) -> bool {
        self.equals(other)
    }
}
