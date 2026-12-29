//! The fields of the program's classes that change.

use std::cell::RefCell;

use super::unsupported;

/// A field that some code sets after its object was made. Every handle of
/// the object sees the one value.
pub struct Field<T>(RefCell<T>);

impl<T: Clone> Field<T> {
    /// The field with its first value.
    pub fn new(x: T) -> Field<T> {
        Field(RefCell::new(x))
    }

    /// `object.field`.
    pub fn get(&self) -> T {
        self.0.borrow().clone()
    }

    /// `object.field = x`.
    pub fn set(&self, x: T) {
        // The value before goes only after the field has the new one.
        drop(self.0.replace(x));
    }
}

/// A static field, one for the program. One without a value yet
/// ([`Static::unset`]) is what Java reads as `null` while its class is being
/// initialised, or while an object is being made ([`Late`]), though its type
/// says it never is; reading it stops the program.
pub struct Static<T>(RefCell<Option<T>>);

impl<T: Clone> Static<T> {
    pub const fn new(x: T) -> Static<T> {
        Static(RefCell::new(Some(x)))
    }

    pub const fn unset() -> Static<T> {
        Static(RefCell::new(None))
    }

    /// `Main.field`.
    pub fn get(&self) -> T {
        let value = self.0.borrow().clone();
        value.unwrap_or_else(|| unsupported("a field read before it has its first value"))
    }

    /// `Main.field = x`.
    pub fn set(&self, x: T) {
        drop(self.0.replace(Some(x)));
    }
}

/// A field of an object that others can see before its constructor has given
/// the field a value.
pub type Late<T> = Static<T>;

/// The fields of the constants of an enum, by their place in it. They are
/// made once and stay to the end of the program, as the constants do.
pub struct Constants<T: 'static>(RefCell<Vec<&'static T>>);

impl<T> Constants<T> {
    pub const fn new() -> Constants<T> {
        Constants(RefCell::new(Vec::new()))
    }

    /// Adds the fields of the next constant.
    pub fn push(&self, fields: T) {
        self.0.borrow_mut().push(Box::leak(Box::new(fields)));
    }

    /// The fields of the constant at `ordinal`. While the enum is being
    /// initialised, a later constant is still `null` in Java.
    pub fn get(&self, ordinal: usize) -> &'static T {
        let fields = self.0.borrow().get(ordinal).copied();
        fields.unwrap_or_else(|| unsupported("an enum constant used before it is made"))
    }
}
