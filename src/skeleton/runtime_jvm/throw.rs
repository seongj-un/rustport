//! The two ways an exception takes: a `Result`, and [`throw`] where a
//! `Result` has no place. [`attempt`] makes both one.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{Throwable, system};

/// What unwinds the stack. The exception waits in [`THROWN`]: a payload has
/// to be `Send`, and a `Throwable` is not.
struct Thrown;

thread_local! {
    static THROWN: RefCell<Option<Throwable>> = const { RefCell::new(None) };
}

/// `throw e` where no `Result` can be given: in `equals`, `hashCode`,
/// `toString`, `compareTo` and an iterator's `hasNext`. It goes up to the
/// next [`attempt`] and prints nothing on the way.
pub fn throw(e: Throwable) -> ! {
    THROWN.set(Some(e));
    resume_unwind(Box::new(Thrown))
}

/// The other way out for a `Result`.
pub trait OrThrow<T> {
    /// The value, or [`throw`] of the exception: for what nobody catches,
    /// and where no `Result` can be given.
    fn or_throw(self) -> T;
}

impl<T> OrThrow<T> for Result<T, Throwable> {
    fn or_throw(self) -> T {
        self.unwrap_or_else(|e| throw(e))
    }
}

/// The body of a `try`: what it gives, or the exception it ended with,
/// whichever way that took. `catch` and `finally` are what the program does
/// with the result.
///
/// What the runtime does not know (`.. is outside rustport's JVM runtime`)
/// is no exception, and goes on to the end of the program.
pub fn attempt<T>(body: impl FnOnce() -> Result<T, Throwable>) -> Result<T, Throwable> {
    // The runtime borrows nothing while code of the program runs, so a
    // collection is whole after any exception.
    catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|payload| {
        match payload.is::<Thrown>().then(|| THROWN.take()).flatten() {
            Some(e) => Err(e),
            None => resume_unwind(payload),
        }
    })
}

/// The whole of `main`: an exception that leaves it is printed as Java does,
/// and the exit status is 1.
pub fn run_main(main: impl FnOnce() -> Result<(), Throwable>) {
    if let Err(e) = attempt(main) {
        system::uncaught(&e);
    }
}
