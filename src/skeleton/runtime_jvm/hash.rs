//! `hashCode()` of the JDK's own classes.

/// `Boolean.hashCode(b)`.
pub fn of_bool(b: bool) -> i32 {
    if b { 1231 } else { 1237 }
}

/// `Long.hashCode(i)`: the two halves mixed.
pub fn of_long(i: i64) -> i32 {
    (i ^ super::ushr(i, 32)) as i32
}
