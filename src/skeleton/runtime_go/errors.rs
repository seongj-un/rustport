//! Go's `error` and the `errors` package: `New`, `Is`, `Unwrap`, `Join`.
//! `errors.As` is outside stage 4; [`Error::downcast_ref`] reads a
//! project error type instead.

use std::any::Any;
use std::fmt as sfmt;
use std::rc::Rc;

/// A non-nil Go `error`. Copies share the value, as Go's interface values
/// do: [`is`] and `==` compare them by identity, like Go's pointer errors.
#[derive(Clone)]
pub struct Error(Rc<dyn ErrorValue>);

/// What a Go error type implements. A project error type implements it
/// with its own `Error()` (and `Unwrap()`, `Is()`) methods.
pub trait ErrorValue: Any {
    /// `Error() string`.
    fn error(&self) -> String;
    /// `Unwrap() error`: the one error it wraps.
    fn unwrap(&self) -> Option<Error> {
        None
    }
    /// `Unwrap() []error`: the errors it wraps (`errors.Join`, several
    /// `%w`).
    fn unwrap_all(&self) -> Vec<Error> {
        Vec::new()
    }
    /// `Is(target error) bool`.
    fn is(&self, _target: &Error) -> bool {
        false
    }
    /// `==` for an error type compared by value (a struct, not a
    /// pointer): whether `other` is the same type with the same value.
    fn equal(&self, _other: &dyn ErrorValue) -> bool {
        false
    }
    /// The Go type, for `%T` and `%!verb(...)`: `*errors.errorString`.
    fn type_name(&self) -> String {
        "error".into()
    }
}

impl Error {
    pub fn new<E: ErrorValue>(value: E) -> Error {
        Error(Rc::new(value))
    }

    /// `err.Error()`.
    pub fn error(&self) -> String {
        self.0.error()
    }

    /// The error value as its concrete type (what `err.(*T)` or
    /// `errors.As` would give for the outermost error).
    pub fn downcast_ref<E: ErrorValue>(&self) -> Option<&E> {
        let any: &dyn Any = &*self.0;
        any.downcast_ref::<E>()
    }

    /// The error's own value.
    pub fn value(&self) -> &dyn ErrorValue {
        &*self.0
    }

    /// Whether both are the same error value.
    pub fn ptr_eq(&self, other: &Error) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn type_name(&self) -> String {
        self.0.type_name()
    }
}

impl PartialEq for Error {
    /// Go's `err == target`: the same value, or equal values of a type
    /// compared by value.
    fn eq(&self, other: &Error) -> bool {
        self.ptr_eq(other) || self.0.equal(&*other.0)
    }
}

impl sfmt::Debug for Error {
    fn fmt(&self, f: &mut sfmt::Formatter<'_>) -> sfmt::Result {
        f.write_str(&self.error())
    }
}

impl sfmt::Display for Error {
    fn fmt(&self, f: &mut sfmt::Formatter<'_>) -> sfmt::Result {
        f.write_str(&self.error())
    }
}

/// What `errors.New` makes: `*errors.errorString`.
#[derive(Debug)]
pub struct ErrorString {
    pub text: String,
    pub type_name: &'static str,
}

impl ErrorValue for ErrorString {
    fn error(&self) -> String {
        self.text.clone()
    }
    fn type_name(&self) -> String {
        self.type_name.into()
    }
}

/// `errors.New(text)`: a new error, equal only to itself.
pub fn new(text: &str) -> Error {
    Error::new(ErrorString {
        text: text.to_string(),
        type_name: "*errors.errorString",
    })
}

/// `errors.Is(err, target)`: whether `err` or an error it wraps is
/// `target` (by `==` or by an `Is` method), depth first through
/// `Unwrap() []error`.
pub fn is(err: &Error, target: &Error) -> bool {
    let mut err = err.clone();
    loop {
        if err == *target || err.0.is(target) {
            return true;
        }
        if let Some(inner) = err.0.unwrap() {
            err = inner;
            continue;
        }
        return err.0.unwrap_all().iter().any(|e| is(e, target));
    }
}

/// `errors.Unwrap(err)`: what its `Unwrap() error` gives; `None` for an
/// error with `Unwrap() []error` or none at all.
pub fn unwrap(err: &Error) -> Option<Error> {
    err.0.unwrap()
}

/// What `errors.Join` makes: `*errors.joinError`.
#[derive(Debug)]
struct JoinError(Vec<Error>);

impl ErrorValue for JoinError {
    fn error(&self) -> String {
        self.0
            .iter()
            .map(Error::error)
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn unwrap_all(&self) -> Vec<Error> {
        self.0.clone()
    }
    fn type_name(&self) -> String {
        "*errors.joinError".into()
    }
}

/// `errors.Join(errs...)`: the non-nil errors together, `None` when there
/// are none.
pub fn join(errs: &[Option<Error>]) -> Option<Error> {
    let list: Vec<Error> = errs.iter().flatten().cloned().collect();
    if list.is_empty() {
        None
    } else {
        Some(Error::new(JoinError(list)))
    }
}

/// A package-level sentinel error (`var ErrX = errors.New("...")`): made
/// once per thread and the same value afterwards, so `errors.Is` finds it.
/// `key` names the sentinel (its Go name with the package).
pub fn sentinel(key: &'static str, text: &'static str) -> Error {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static SENTINELS: RefCell<HashMap<&'static str, Error>> = RefCell::new(HashMap::new());
    }
    SENTINELS.with(|map| {
        map.borrow_mut()
            .entry(key)
            .or_insert_with(|| new(text))
            .clone()
    })
}
