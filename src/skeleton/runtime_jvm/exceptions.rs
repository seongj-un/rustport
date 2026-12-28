//! The exceptions of the collections.

use super::{Text, Throwable, throw};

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

pub(super) fn illegal_argument(message: impl Text) -> Throwable {
    Throwable::new("java.lang.IllegalArgumentException", message)
}

pub(super) fn index_out_of_bounds(message: &str) -> Throwable {
    Throwable::new("java.lang.IndexOutOfBoundsException", message)
}

/// `IOException: Stream closed`.
pub(super) fn stream_closed() -> Throwable {
    Throwable::new("java.io.IOException", "Stream closed")
}

/// `IOException` for an error of the system, with the system's text.
pub(super) fn io_error(e: &std::io::Error) -> Throwable {
    let text = e.to_string();
    let code = e.raw_os_error().map(|n| format!(" (os error {n})"));
    let text = code
        .and_then(|code| text.strip_suffix(&code))
        .unwrap_or(&text);
    Throwable::new("java.io.IOException", text)
}

/// `NullPointerException` with the text the JVM makes for it.
pub(super) fn null_pointer_message(message: &str) -> Throwable {
    Throwable::new("java.lang.NullPointerException", message)
}

/// `ClassCastException` for an object of class `from`, with the text the
/// JVM makes for it.
pub(super) fn class_cast(from: &str, to: &str) -> Throwable {
    const JDK: &str = "module java.base of loader 'bootstrap'";
    const PROGRAM: &str = "unnamed module of loader 'app'";
    let of = |class: &str| match class.starts_with("java.") {
        true => JDK,
        false => PROGRAM,
    };
    let modules = if of(from) == of(to) {
        [from, " and ", to, " are in ", of(from)].concat()
    } else {
        [from, " is in ", of(from), "; ", to, " is in ", of(to)].concat()
    };
    let message = [
        "class ",
        from,
        " cannot be cast to class ",
        to,
        " (",
        &modules,
        ")",
    ]
    .concat();
    Throwable::new("java.lang.ClassCastException", message)
}

/// `UnsupportedOperationException`, thrown.
pub(super) fn unsupported_operation() -> ! {
    throw(plain("java.lang.UnsupportedOperationException"))
}

/// `NullPointerException` where a collection takes no `null`, thrown.
pub(super) fn null_pointer() -> ! {
    throw(plain("java.lang.NullPointerException"))
}
