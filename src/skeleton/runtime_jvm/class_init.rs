//! When a class is initialised: once, at its first use.

use std::cell::{Cell, RefCell};

use super::{Throwable, attempt, throw};

#[derive(Clone, Copy, PartialEq)]
enum State {
    Waiting,
    /// Its initialiser runs, or ran to its end.
    Started,
    Failed,
}

/// What Java keeps of a class: whether its static fields have their values.
/// Each class of the program with a static initialiser has one, and every
/// use that initialises the class in Java calls [`run`](ClassInit::run)
/// first.
pub struct ClassInit {
    /// `shop.Main$Row`.
    class: &'static str,
    state: Cell<State>,
    failure: RefCell<Option<Throwable>>,
}

impl ClassInit {
    pub const fn new(class: &'static str) -> ClassInit {
        ClassInit {
            class,
            state: Cell::new(State::Waiting),
            failure: RefCell::new(None),
        }
    }

    /// Runs `init` at the first use of the class. A use of the class by
    /// `init` itself goes on with the fields as they are, as in Java.
    ///
    /// An exception that leaves `init` is thrown inside an
    /// `ExceptionInInitializerError` (an `Error` as it is), and every later
    /// use of the class throws a `NoClassDefFoundError`.
    pub fn run(&self, init: impl FnOnce() -> Result<(), Throwable>) {
        match self.state.get() {
            State::Waiting => self.state.set(State::Started),
            State::Started => return,
            State::Failed => throw(self.failed_before()),
        }
        let Err(e) = attempt(init) else {
            return;
        };
        self.state.set(State::Failed);
        self.failure.replace(Some(e.clone()));
        if e.is_instance("java.lang.Error") {
            throw(e);
        }
        throw(Throwable::without_message(FAILED).with_cause(e))
    }

    fn failed_before(&self) -> Throwable {
        let cause = self.failure.borrow().as_ref().map(|e| {
            let text = format!("Exception {} [in thread \"main\"]", e.to_jstring());
            Throwable::new(FAILED, text)
        });
        let message = format!("Could not initialize class {}", self.class);
        Throwable::new("java.lang.NoClassDefFoundError", message).with_cause(cause)
    }
}

const FAILED: &str = "java.lang.ExceptionInInitializerError";
