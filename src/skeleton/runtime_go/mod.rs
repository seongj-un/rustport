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
pub mod scan;
pub mod slices;
pub mod sort;
pub mod strconv;
pub mod strings;
pub mod tables;
pub mod unicode;
pub mod utf8;

use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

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

// The panic that unwinds: its text for stderr, and where it started.
thread_local! {
    static PANIC: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

// Issue #313: a Go program that panics runs its deferred calls, writes
// `panic: ..` to stderr and exits with 2, where Rust writes `thread 'main'
// panicked at ..` first and exits with 101. `src/main.rs` keeps the value
// this gives until `main` ends, so a panic drops it last, after the
// deferred calls. Not public, and its type and `Drop` are inside the
// function: the prompt outline shows a file's public items and impls.
pub(crate) fn end_panics() -> impl Sized {
    struct End;
    impl Drop for End {
        fn drop(&mut self) {
            if let Some((text, place)) = PANIC.take() {
                end_panic(&text, &place);
            }
        }
    }
    let rust = std::panic::take_hook();
    let main = std::thread::current().id();
    let faulted = AtomicBool::new(false);
    std::panic::set_hook(Box::new(move |info| {
        // Only this thread is Go's `main`; `End` never sees another's panic.
        if std::thread::current().id() != main {
            return rust(info);
        }
        let payload = info.payload();
        let text = match payload.downcast_ref::<String>() {
            Some(text) => text.as_str(),
            None => payload.downcast_ref::<&str>().copied().unwrap_or(""),
        };
        // A fault of the conversion stays as Rust ends it, with 101, so it
        // never passes for a panic of the original. When a deferred call has
        // it after a panic, or panics after it, Rust would abort instead.
        let before = faulted.load(Ordering::Relaxed);
        if before || conversion_fault(text) {
            faulted.store(true, Ordering::Relaxed);
            rust(info);
            if before || PANIC.take().is_some() {
                os::exit(101);
            }
            return;
        }
        let text = format!("panic: {}", go_panic_text(text).replace('\n', "\n\t"));
        let place = info.location().map(|at| at.to_string()).unwrap_or_default();
        match PANIC.take() {
            None => PANIC.set(Some((text, place))),
            // A deferred call panicked too. Rust aborts when that leaves
            // the drop it runs in, so the program ends here.
            Some((first, _)) => end_panic(&format!("{first}\n\t{text}"), &place),
        }
    }));
    End
}

// Whether `text` is of a stop only a conversion has, where Go goes on or
// never comes: a function not written (the skeleton's `todo!()`, no other
// text), a branch the answer calls impossible, a `RefCell` borrowed twice, a
// text cut inside a character, a map read without its key, and arithmetic
// that wraps in Go.
fn conversion_fault(text: &str) -> bool {
    text == "not yet implemented"
        || text == "no entry found for key"
        || text.starts_with("internal error: entered unreachable code")
        || text.starts_with("RefCell already ")
        || text.starts_with("assertion failed: self.is_char_boundary(")
        || text.contains(" is not a char boundary; ")
        || text.ends_with(" of range should be a character boundary")
        || (text.starts_with("attempt to ") && text.ends_with(" with overflow"))
}

// Go's trace names the original's functions and lines; here it is the place
// in the converted code. `GOTRACEBACK=none` leaves it out, as in Go.
fn end_panic(text: &str, place: &str) -> ! {
    let mut out = format!("{text}\n");
    if !matches!(os::getenv("GOTRACEBACK").as_str(), "none" | "0") {
        out.push_str(&format!("\ngoroutine 1 [running]:\n\t{place}\n"));
    }
    io::Writer::write(&mut os::stderr(), out.as_bytes());
    os::exit(2)
}

// Go's text for what one of Rust's own checks stopped; any other text is the
// program's.
fn go_panic_text(text: &str) -> String {
    // An index that is negative in Go is past i64::MAX as a usize.
    let int = |n: &str| n.parse::<u64>().ok().map(|n| n as i64);
    let two = |start: &str, middle: &str| {
        let (a, b) = text.strip_prefix(start)?.split_once(middle)?;
        Some((int(a)?, int(b)?))
    };
    let slice = "slice bounds out of range";
    let end = |b: i64, what: &str, len: i64| {
        if b < 0 {
            format!("{slice} [:{b}]")
        } else {
            format!("{slice} [:{b}] with {what} {len}")
        }
    };
    let fault = if let Some((len, i)) =
        two("index out of bounds: the len is ", " but the index is ")
    {
        if i < 0 {
            format!("index out of range [{i}]")
        } else {
            format!("index out of range [{i}] with length {len}")
        }
    } else if let Some((b, cap)) = two("range end index ", " out of range for slice of length ") {
        end(b, "capacity", cap)
    } else if let Some((b, len)) = two("end byte index ", " is out of bounds for string of length ")
    {
        end(b, "length", len)
    } else if let Some((a, b)) = two("range start index ", " out of range for slice of length ")
        .or_else(|| {
            two(
                "start byte index ",
                " is out of bounds for string of length ",
            )
        })
        .or_else(|| two("slice index starts at ", " but ends at "))
        .or_else(|| two("byte range starts at ", " but ends at "))
    {
        if a < 0 {
            format!("{slice} [{a}:]")
        } else {
            format!("{slice} [{a}:{b}]")
        }
    } else {
        match text {
            "attempt to divide by zero"
            | "attempt to calculate the remainder with a divisor of zero" => {
                "integer divide by zero".to_string()
            }
            "called `Option::unwrap()` on a `None` value" => {
                "invalid memory address or nil pointer dereference".to_string()
            }
            _ => return text.to_string(),
        }
    };
    format!("runtime error: {fault}")
}

// Go's conversions of a float to an integer type, with the values Go 1.27
// gives on linux/amd64 (issue #77; `go_expected.go` checks them). A value
// in range truncates toward zero, as Rust's `as` does. NaN, ±Inf and
// values out of range give what the CPU's conversion gives: int64 and
// int32 the smallest value, the narrower types the int32 result cut to
// their width, uint32 the int64 result cut, uint64 its own rule. Rust's
// `as` saturates instead and gives 0 for NaN. `x` is an f64 or an f32
// (widened exactly). `int(x)` is `float_to_i64`, `uint(x)` is
// `float_to_u64`.

const TWO_63: f64 = 9_223_372_036_854_775_808.0;

/// `int64(x)` (and `int(x)`): `math.MinInt64` when `x` truncated is not an
/// int64.
pub fn float_to_i64(x: impl Into<f64>) -> i64 {
    let x = x.into();
    if (-TWO_63..TWO_63).contains(&x) {
        x as i64
    } else {
        i64::MIN
    }
}

/// `int32(x)`: `math.MinInt32` when `x` truncated is not an int32.
pub fn float_to_i32(x: impl Into<f64>) -> i32 {
    let x = x.into();
    if x > -2_147_483_649.0 && x < 2_147_483_648.0 {
        x as i32
    } else {
        i32::MIN
    }
}

/// `int16(x)`: the int32 conversion cut to 16 bits (`int16(65535.0)` is
/// -1, `int16(1e10)` is 0).
pub fn float_to_i16(x: impl Into<f64>) -> i16 {
    float_to_i32(x) as i16
}

/// `int8(x)`: the int32 conversion cut to 8 bits (`int8(300.0)` is 44).
pub fn float_to_i8(x: impl Into<f64>) -> i8 {
    float_to_i32(x) as i8
}

/// `uint64(x)` (and `uint(x)`): below 2^63 the int64 conversion's bits
/// (`uint64(-1.0)` is MaxUint64, NaN and -Inf give 1<<63); from 2^63 on,
/// `x - 2^63` converted that way with the top bit set (`uint64(+Inf)` is
/// 1<<63).
pub fn float_to_u64(x: impl Into<f64>) -> u64 {
    let x = x.into();
    if x < TWO_63 {
        float_to_i64(x) as u64
    } else {
        float_to_i64(x - TWO_63) as u64 | 1 << 63
    }
}

/// `uint32(x)`: the int64 conversion cut to 32 bits (`uint32(-1.0)` is
/// MaxUint32, `uint32(1e10)` is 1410065408).
pub fn float_to_u32(x: impl Into<f64>) -> u32 {
    float_to_i64(x) as u32
}

/// `uint16(x)`: the int32 conversion cut to 16 bits.
pub fn float_to_u16(x: impl Into<f64>) -> u16 {
    float_to_i32(x) as u16
}

/// `uint8(x)`: the int32 conversion cut to 8 bits (`uint8(-129.0)` is
/// 127).
pub fn float_to_u8(x: impl Into<f64>) -> u8 {
    float_to_i32(x) as u8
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
