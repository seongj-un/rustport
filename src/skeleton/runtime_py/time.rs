//! Python's `time.sleep`, for a program that calls it (issue #256).

use super::{Num, PyErr};

/// `time.sleep(seconds)`, an int or a float. What the program wrote before
/// is not flushed by it, as in Python: see `stdout::flush`. A negative
/// number is `ValueError: sleep length must be non-negative`.
pub fn sleep(seconds: impl Into<Num>) -> Result<(), PyErr> {
    let too_large = |message| Err(PyErr::new("OverflowError", message));
    let nanos = match seconds.into() {
        Num::Int(n) => match n.checked_mul(1_000_000_000) {
            Some(nanos) => nanos,
            None => return too_large("timestamp too large to convert to C PyTime_t"),
        },
        Num::Float(x) if x.is_nan() => {
            return Err(PyErr::value_error("Invalid value NaN (not a number)"));
        }
        // Rounded away from zero, so the least bit below zero is negative.
        Num::Float(x) => {
            let nanos = (x * 1e9).abs().ceil().copysign(x);
            if !(i64::MIN as f64..-(i64::MIN as f64)).contains(&nanos) {
                return too_large("timestamp out of range for platform time_t");
            }
            nanos as i64
        }
    };
    match u64::try_from(nanos) {
        Ok(nanos) => std::thread::sleep(std::time::Duration::from_nanos(nanos)),
        Err(_) => return Err(PyErr::value_error("sleep length must be non-negative")),
    }
    Ok(())
}

/// `sys.stdout`, for a program that shows something before it waits.
pub mod stdout {
    /// `sys.stdout.flush()` and the `flush=True` of `print`: a line that
    /// has no end yet is shown before the wait.
    pub fn flush() {
        use std::io::Write;
        if std::io::stdout().flush().is_err() {
            super::super::sys::exit(1);
        }
    }
}
