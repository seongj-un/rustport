//! The Go runtime every converted Go crate gets as `src/go.rs` and its
//! submodules in `src/go/` (stage 4 decision 6, `docs/convert-go.md`): the
//! parts of Go's standard library a converted program needs, with the
//! results and messages of Go 1.27 (`go_expected.go` in rustport checks
//! them against a real Go run).
//!
//! Conventions, so converted code reads the same everywhere:
//! - `(T, error)` is `Result<T, go::Error>`; `error` alone is
//!   `Result<(), go::Error>`; a nil error is `Ok` or `None`.
//! - Writes that give `(n int, err error)` (`fmt.Fprintf`, `Write`,
//!   `WriteString`) give `(usize, Option<go::Error>)`, so a call whose
//!   result Go ignores needs nothing in Rust either.
//! - `rune` is `i32`, `byte` is `u8`, `int` is `i64`.
//! - The functions that change files have names of their own starting with
//!   `rt_` (`go::os::rt_write_file`); the answer check refuses them in a
//!   function whose original changes no file.
//! - Formatting takes its arguments as [`V`] values (`go::fmt::printf("%d
//!   %s\n", &[go::v(&n), go::v(&name)])`), or through the macros
//!   (`go::printf!("%d %s\n", n, name)`), which expect `go` in scope.

#![allow(dead_code, unused_macros)]
// Converted crates are edition 2021, which has no `if let` chains.
#![allow(clippy::collapsible_if)]

pub mod bufio;
pub mod cmp;
pub mod errors;
pub mod flag;
pub mod fmt;
pub mod io;
pub mod maps;
pub mod math;
pub mod os;
pub mod slices;
pub mod sort;
pub mod strconv;
pub mod strings;
pub mod tables;
pub mod unicode;
pub mod utf8;

use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

#[allow(unused_imports)]
pub use errors::Error;
pub use fmt::{V, Value};

/// A Go pointer to a value several owners share, what `flag.String`
/// returns: [`Ptr::get`] reads `*p`, [`Ptr::set`] writes it.
#[derive(Debug, Default)]
pub struct Ptr<T>(Rc<RefCell<T>>);

impl<T> Clone for Ptr<T> {
    fn clone(&self) -> Self {
        Ptr(Rc::clone(&self.0))
    }
}

impl<T> Ptr<T> {
    pub fn new(value: T) -> Ptr<T> {
        Ptr(Rc::new(RefCell::new(value)))
    }

    /// `*p`.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.0.borrow().clone()
    }

    /// `*p = value`.
    pub fn set(&self, value: T) {
        *self.0.borrow_mut() = value;
    }

    pub fn borrow(&self) -> Ref<'_, T> {
        self.0.borrow()
    }

    pub fn borrow_mut(&self) -> RefMut<'_, T> {
        self.0.borrow_mut()
    }

    /// Whether two pointers point at the same value (`p == q`).
    pub fn ptr_eq(&self, other: &Ptr<T>) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A formatting argument: `go::v(&x)` is `x.value()`.
pub fn v<T: Value + ?Sized>(x: &T) -> V {
    x.value()
}

// The macros name `go::` at the place they are used: every converted
// module has `use crate::go;`.

/// `fmt.Printf(format, args...)`: `go::printf!("%d\n", n)`.
macro_rules! printf {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        go::fmt::printf($format, &[$(go::v(&$arg)),*])
    };
}

/// `fmt.Sprintf(format, args...)`.
macro_rules! sprintf {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        go::fmt::sprintf($format, &[$(go::v(&$arg)),*])
    };
}

/// `fmt.Fprintf(w, format, args...)`: `go::fprintf!(&mut w, "%s\n", s)`.
macro_rules! fprintf {
    ($w:expr, $format:expr $(, $arg:expr)* $(,)?) => {
        go::fmt::fprintf($w, $format, &[$(go::v(&$arg)),*])
    };
}

/// `fmt.Println(args...)`.
macro_rules! println {
    ($($arg:expr),* $(,)?) => {
        go::fmt::println(&[$(go::v(&$arg)),*])
    };
}

/// `fmt.Fprintln(w, args...)`.
macro_rules! fprintln {
    ($w:expr $(, $arg:expr)* $(,)?) => {
        go::fmt::fprintln($w, &[$(go::v(&$arg)),*])
    };
}

/// `fmt.Errorf(format, args...)`.
macro_rules! errorf {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        go::fmt::errorf($format, &[$(go::v(&$arg)),*])
    };
}

#[allow(unused_imports)]
pub(crate) use {errorf, fprintf, fprintln, printf, println, sprintf};
