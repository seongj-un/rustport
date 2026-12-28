//! `java.util.Objects`. `Objects.hash(a, b)` is `jvm::hash!(a, b)`.

use super::{Comparator, JString, Object, Text, Throwable, Value};

/// `Objects.equals(a, b)`: `null` equals `null`.
pub fn equals<T: Object>(a: &T, b: &T) -> bool {
    a.equals(b)
}

/// `Objects.hashCode(x)`: 0 for `null`.
pub fn hash_code<T: Object>(x: &T) -> i32 {
    x.hash_code()
}

/// `Objects.toString(x)`: `null` for `null`.
pub fn to_string<T: Value + ?Sized>(x: &T) -> JString {
    x.to_value_v().to_jstring()
}

/// `Objects.toString(x, other)`: `other` for `null`.
pub fn to_string_or<T: Object>(x: &Option<T>, other: impl Into<JString>) -> JString {
    match x {
        Some(x) => x.to_jstring(),
        None => other.into(),
    }
}

/// `Objects.requireNonNull(x)`: `NullPointerException` for `null`.
pub fn require_non_null<T>(x: Option<T>) -> Result<T, Throwable> {
    x.ok_or_else(|| Throwable::without_message("java.lang.NullPointerException"))
}

/// `Objects.requireNonNull(x, message)`.
pub fn require_non_null_message<T>(x: Option<T>, message: impl Text) -> Result<T, Throwable> {
    x.ok_or_else(|| Throwable::new("java.lang.NullPointerException", message))
}

/// `Objects.requireNonNullElse(x, other)`.
pub fn require_non_null_else<T>(x: Option<T>, other: T) -> T {
    x.unwrap_or(other)
}

/// `Objects.isNull(x)`.
pub fn is_null<T>(x: &Option<T>) -> bool {
    x.is_none()
}

/// `Objects.nonNull(x)`.
pub fn non_null<T>(x: &Option<T>) -> bool {
    x.is_some()
}

/// `Objects.compare(a, b, by)`: 0 for the same object without asking `by`.
pub fn compare<T: Object>(a: &T, b: &T, by: &Comparator<T>) -> i32 {
    if a.same(b) { 0 } else { by.compare(a, b) }
}
