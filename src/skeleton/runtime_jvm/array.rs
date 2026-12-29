//! Java arrays.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use super::object::{AnyObject, identity_methods};
use super::{JString, Object, OrThrow, Throwable, V, identity_text};

/// A Java array, `T[]`. Copies are the same array; [`Array::clone_array`]
/// is Java's `clone()`. An array with places that may be `null`
/// (`new String[3]`) is an `Array<Option<JString>>`.
///
/// An index outside the array is `ArrayIndexOutOfBoundsException`: as a
/// `Result` from [`get`](Array::get) and [`set`](Array::set), thrown from
/// [`at`](Array::at) and [`put`](Array::put).
pub struct Array<T>(Rc<RefCell<Vec<T>>>);

impl<T> Clone for Array<T> {
    fn clone(&self) -> Array<T> {
        Array(self.0.clone())
    }
}

/// What the places of a new array hold: 0, `false`, `'\0'` or `null`.
pub trait Initial: Clone {
    /// What the JVM calls an array of them.
    #[doc(hidden)]
    const ARRAY: &'static str = "object array";

    fn initial() -> Self;
}

macro_rules! initial {
    ($($t:ty, $name:literal: $x:expr;)*) => {$(
        impl Initial for $t {
            const ARRAY: &'static str = $name;

            fn initial() -> $t {
                $x
            }
        }
    )*};
}

initial! {
    bool, "boolean": false;
    i8, "byte": 0;
    i16, "short": 0;
    u16, "char": 0;
    i32, "int": 0;
    i64, "long": 0;
    f32, "float": 0.0;
    f64, "double": 0.0;
}

impl<T: Clone> Initial for Option<T> {
    fn initial() -> Option<T> {
        None
    }
}

/// `NegativeArraySizeException: -1`.
pub(super) fn size(length: i32) -> Result<usize, Throwable> {
    usize::try_from(length)
        .map_err(|_| Throwable::new("java.lang.NegativeArraySizeException", length.to_string()))
}

pub(super) fn bad_index(index: i32, length: usize) -> Throwable {
    Throwable::new(
        "java.lang.ArrayIndexOutOfBoundsException",
        format!("Index {index} out of bounds for length {length}"),
    )
}

/// The exception of an array copied from or to places it does not have.
pub(super) fn bad_copy(what: &str) -> Throwable {
    Throwable::new(
        "java.lang.ArrayIndexOutOfBoundsException",
        ["arraycopy: ", what].concat(),
    )
}

impl<T: Initial> Array<T> {
    /// `new int[length]`.
    pub fn new(length: i32) -> Result<Array<T>, Throwable> {
        Ok(vec![T::initial(); size(length)?].into())
    }

    /// `new int[rows][columns]`.
    pub fn new_2d(rows: i32, columns: i32) -> Result<Array<Array<T>>, Throwable> {
        size(rows)?;
        size(columns)?;
        Array::build(rows, |_| Array::new(columns))
    }

    /// `new int[a][b][c]`.
    pub fn new_3d(a: i32, b: i32, c: i32) -> Result<Array<Array<Array<T>>>, Throwable> {
        for length in [a, b, c] {
            size(length)?;
        }
        Array::build(a, |_| Array::new_2d(b, c))
    }
}

impl<T: Clone> Array<T> {
    /// `{a, b, c}`, `new int[] {a, b, c}`.
    pub fn of(elements: impl IntoIterator<Item = T>) -> Array<T> {
        elements.into_iter().collect()
    }

    /// An array of what `element` gives for each index, in order.
    pub fn build(
        length: i32,
        mut element: impl FnMut(i32) -> Result<T, Throwable>,
    ) -> Result<Array<T>, Throwable> {
        let length = size(length)? as i32;
        (0..length).map(&mut element).collect()
    }

    /// `a.length`.
    pub fn length(&self) -> i32 {
        self.0.borrow().len() as i32
    }

    /// `a[index]`.
    pub fn get(&self, index: i32) -> Result<T, Throwable> {
        let elements = self.0.borrow();
        usize::try_from(index)
            .ok()
            .and_then(|i| elements.get(i).cloned())
            .ok_or_else(|| bad_index(index, elements.len()))
    }

    /// `a[index] = x`.
    pub fn set(&self, index: i32, x: T) -> Result<(), Throwable> {
        let mut elements = self.0.borrow_mut();
        let length = elements.len();
        let place = usize::try_from(index)
            .ok()
            .and_then(|i| elements.get_mut(i))
            .ok_or_else(|| bad_index(index, length))?;
        *place = x;
        Ok(())
    }

    /// `a[index]`: [`get`](Array::get) with the exception thrown.
    pub fn at(&self, index: i32) -> T {
        self.get(index).or_throw()
    }

    /// `a[index] = x`: [`set`](Array::set) with the exception thrown.
    pub fn put(&self, index: i32, x: T) {
        self.set(index, x).or_throw();
    }

    /// `a.clone()`: another array with the same elements.
    pub fn clone_array(&self) -> Array<T> {
        self.to_vec().into()
    }

    /// `a == b`: the same array.
    pub fn same(&self, other: &Array<T>) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// The elements as they are now.
    pub fn to_vec(&self) -> Vec<T> {
        self.0.borrow().clone()
    }

    /// What `f` makes of the elements, while they are borrowed: `f` must not
    /// run code of the program.
    pub(super) fn places(&self) -> &RefCell<Vec<T>> {
        &self.0
    }

    pub(super) fn with<R>(&self, f: impl FnOnce(&mut Vec<T>) -> R) -> R {
        f(&mut self.0.borrow_mut())
    }
}

impl<T> From<Vec<T>> for Array<T> {
    fn from(elements: Vec<T>) -> Array<T> {
        Array(Rc::new(RefCell::new(elements)))
    }
}

impl<T> FromIterator<T> for Array<T> {
    fn from_iter<I: IntoIterator<Item = T>>(elements: I) -> Array<T> {
        elements.into_iter().collect::<Vec<T>>().into()
    }
}

/// `for (T x : a)`: each element as it is when the loop comes to it.
pub struct ArrayElements<T> {
    array: Array<T>,
    next: usize,
}

impl<T: Clone> Iterator for ArrayElements<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        let x = self.array.0.borrow().get(self.next).cloned()?;
        self.next += 1;
        Some(x)
    }
}

impl<T: Clone> IntoIterator for &Array<T> {
    type Item = T;
    type IntoIter = ArrayElements<T>;

    fn into_iter(self) -> ArrayElements<T> {
        self.clone().into_iter()
    }
}

impl<T: Clone> IntoIterator for Array<T> {
    type Item = T;
    type IntoIter = ArrayElements<T>;

    fn into_iter(self) -> ArrayElements<T> {
        ArrayElements {
            array: self,
            next: 0,
        }
    }
}

/// What stands for the class of every array.
pub(super) const CLASS: &str = "an array";

/// An array equals only itself; `jvm::arrays::equals` compares elements.
impl<T: Object> Object for Array<T> {
    /// `(Object[]) x` is right for every array of objects, and the program
    /// stops for one with elements of another Rust type.
    const GENERIC: &'static str = if T::PLAIN { "" } else { CLASS };

    identity_methods!(CLASS);

    fn equals_v(&self, other: &V) -> bool {
        self.same_any(other)
    }

    fn compare_v(&self, _other: &V) -> Option<i32> {
        None
    }

    fn to_jstring(&self) -> JString {
        identity_text(self.class_name())
    }

    fn deep_text(&self) -> JString {
        super::arrays::deep_to_string(self)
    }

    fn deep_equals(&self, other: &Array<T>) -> bool {
        self.same(other) || super::arrays::deep_equals(self, other)
    }
}

impl<T: fmt::Debug> fmt::Debug for Array<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.borrow().fmt(f)
    }
}
