//! The exceptions of the collections.

use super::{Throwable, throw};

fn plain(class: &str) -> Throwable {
    Throwable::without_message(class)
}

pub(super) fn no_such_element() -> Throwable {
    plain("java.util.NoSuchElementException")
}

pub(super) fn concurrent_modification() -> Throwable {
    plain("java.util.ConcurrentModificationException")
}

pub(super) fn illegal_state() -> Throwable {
    plain("java.lang.IllegalStateException")
}

pub(super) fn illegal_argument(message: &str) -> Throwable {
    Throwable::new("java.lang.IllegalArgumentException", message)
}

pub(super) fn index_out_of_bounds(message: &str) -> Throwable {
    Throwable::new("java.lang.IndexOutOfBoundsException", message)
}

/// `UnsupportedOperationException`, thrown.
pub(super) fn unsupported_operation() -> ! {
    throw(plain("java.lang.UnsupportedOperationException"))
}

/// `NullPointerException` where a collection takes no `null`, thrown.
pub(super) fn null_pointer() -> ! {
    throw(plain("java.lang.NullPointerException"))
}
