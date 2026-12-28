//! `java.lang.Throwable` as a value.

use std::fmt;
use std::rc::Rc;

use super::JString;

/// A thrown Java exception. Copies are the same exception, as Java's
/// references are.
#[derive(Clone)]
pub struct Throwable(Rc<Inner>);

struct Inner {
    class: String,
    message: Option<JString>,
}

impl Throwable {
    /// `new X(message)` for the exception class `class`, by its full name
    /// (`"java.lang.IllegalStateException"`).
    pub fn new(class: &str, message: impl Into<JString>) -> Throwable {
        Throwable(Rc::new(Inner {
            class: class.to_string(),
            message: Some(message.into()),
        }))
    }

    /// `new X()` for the exception class `class`: its message is `null`.
    pub fn without_message(class: &str) -> Throwable {
        Throwable(Rc::new(Inner {
            class: class.to_string(),
            message: None,
        }))
    }

    /// `e.getClass().getName()`.
    pub fn class_name(&self) -> &str {
        &self.0.class
    }

    /// `e.toString()`: `class: message`, or the class alone.
    pub fn to_jstring(&self) -> JString {
        match &self.0.message {
            Some(message) => JString::new(&self.0.class).concat(": ").concat(message),
            None => JString::new(&self.0.class),
        }
    }
}

impl fmt::Display for Throwable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_jstring().fmt(f)
    }
}

impl fmt::Debug for Throwable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
