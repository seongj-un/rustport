//! Values across the boundary, written by rustport (the same file for
//! every Python partial conversion; `docs/partial.md`). A Python value
//! becomes a Rust value only when its type is exactly the one the core
//! function takes (a subclass, an `int` where a `float` goes, an `int`
//! beyond i64 are not): otherwise the call goes back to the original
//! Python function, and the linking code counts it.

use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

use indexmap::{IndexMap, IndexSet};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyFrozenSet, PyInt, PyList, PySet, PyString, PyTuple};

use partial_core::py::Num;

/// The runtime's message when an `int` operation leaves i64
/// (`src/py.rs`); the original Python computes those.
pub const INT_OVERFLOW: &str = "integer overflow (Python int beyond 64 bits is outside rustport v1)";

/// Why a value did not cross: an `int` beyond i64, another type, or a
/// record whose class the linking code did not register (or that could
/// not be made again): rustport's own failure, which `compare` counts as
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    IntRange,
    Type,
    Record,
}

impl Why {
    fn as_str(self) -> &'static str {
        match self {
            Why::IntRange => "int-range",
            Why::Type => "type",
            Why::Record => "record",
        }
    }
}

thread_local! {
    static CLASSES: RefCell<Option<Py<PyAny>>> = const { RefCell::new(None) };
}

/// The record registry (`sys._rustport_classes`), looked up once per call
/// of a core function that hands over or gets back a record, and kept
/// while that call's values convert (issue #92: a lookup per record
/// instance made each call cost more with every record it handed over).
/// Dropping it, at the end of the call, forgets it.
pub struct Classes<'py> {
    _py: Python<'py>,
}

impl<'py> Classes<'py> {
    pub fn look_up(py: Python<'py>) -> Self {
        let found = py
            .import("sys")
            .ok()
            .and_then(|sys| sys.getattr("_rustport_classes").ok())
            .map(Bound::unbind);
        CLASSES.with(|c| c.replace(found));
        Classes { _py: py }
    }
}

impl Drop for Classes<'_> {
    fn drop(&mut self) {
        // The registry's reference goes while the interpreter is attached.
        let _ = CLASSES.with(|c| c.take());
    }
}

/// The class the linking code registered for a record
/// (`sys._rustport_classes["geom.py:Point"]`, set right after the class
/// statement): from the registry of the call (`Classes`), else looked up.
fn registered<'py>(py: Python<'py>, key: &str) -> Option<Bound<'py, PyAny>> {
    let kept = CLASSES.with(|c| c.borrow().as_ref().map(|classes| classes.bind(py).clone()));
    let classes = match kept {
        Some(classes) => classes,
        None => py.import("sys").ok()?.getattr("_rustport_classes").ok()?,
    };
    classes.get_item(key).ok()
}

/// Whether `o` is an instance of exactly the record's class (a subclass
/// goes back to the original).
pub fn record_of(o: &Bound<'_, PyAny>, key: &str) -> Result<(), Why> {
    let class = registered(o.py(), key).ok_or(Why::Record)?;
    if o.get_type().as_ptr() == class.as_ptr() {
        Ok(())
    } else {
        Err(Why::Type)
    }
}

/// Whether `o` is the record's class itself (a class method's `cls`).
pub fn is_class(o: &Bound<'_, PyAny>, key: &str) -> Result<(), Why> {
    let class = registered(o.py(), key).ok_or(Why::Record)?;
    if o.as_ptr() == class.as_ptr() {
        Ok(())
    } else {
        Err(Why::Type)
    }
}

/// A record's field, by its Python name.
pub fn field<'py>(o: &Bound<'py, PyAny>, name: &str) -> Result<Bound<'py, PyAny>, Why> {
    o.getattr(name).map_err(|_| Why::Type)
}

/// A dataclass instance of these fields, made as `copy.copy` makes one:
/// `object.__new__(cls)`, then `object.__setattr__` per field (a frozen or
/// slots class too; `__init__` does not run, and the record has none of
/// its own).
pub fn dataclass<'py>(
    py: Python<'py>,
    key: &str,
    fields: &[(&str, Bound<'py, PyAny>)],
) -> PyResult<Bound<'py, PyAny>> {
    let class = registered(py, key)
        .ok_or_else(|| pyo3::exceptions::PyLookupError::new_err(key.to_string()))?;
    // `object` itself, without importing `builtins` per instance.
    let object = py.get_type::<PyAny>();
    let made = object.call_method1("__new__", (&class,))?;
    for (name, value) in fields {
        object.call_method1("__setattr__", (&made, *name, value))?;
    }
    Ok(made)
}

/// A NamedTuple instance: the class called with the fields in order.
pub fn named_tuple<'py>(
    py: Python<'py>,
    key: &str,
    values: Vec<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let class = registered(py, key)
        .ok_or_else(|| pyo3::exceptions::PyLookupError::new_err(key.to_string()))?;
    class.call1(PyTuple::new(py, values)?)
}

/// A Python value as the Rust value of the core function's parameter.
pub trait FromPy: Sized {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why>;
}

/// A Rust value the core function returned, as a Python value.
pub trait ToPy {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>>;
}

impl FromPy for i64 {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        if !o.is_exact_instance_of::<PyInt>() {
            return Err(Why::Type);
        }
        o.extract::<i64>().map_err(|_| Why::IntRange)
    }
}

impl FromPy for f64 {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        if !o.is_exact_instance_of::<PyFloat>() {
            return Err(Why::Type);
        }
        o.extract::<f64>().map_err(|_| Why::Type)
    }
}

impl FromPy for bool {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        if !o.is_exact_instance_of::<PyBool>() {
            return Err(Why::Type);
        }
        o.extract::<bool>().map_err(|_| Why::Type)
    }
}

impl FromPy for String {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        if !o.is_exact_instance_of::<PyString>() {
            return Err(Why::Type);
        }
        // A lone surrogate has no UTF-8 form.
        o.extract::<String>().map_err(|_| Why::Type)
    }
}

impl FromPy for Num {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        if o.is_exact_instance_of::<PyInt>() {
            return i64::from_py(o).map(Num::Int);
        }
        f64::from_py(o).map(Num::Float)
    }
}

impl<T: FromPy> FromPy for Option<T> {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        if o.is_none() {
            return Ok(None);
        }
        T::from_py(o).map(Some)
    }
}

impl<T: FromPy> FromPy for Vec<T> {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        // `list[T]` and `tuple[T, ...]` both become `Vec<T>`.
        if o.is_exact_instance_of::<PyList>() {
            let list = o.cast::<PyList>().map_err(|_| Why::Type)?;
            return list.iter().map(|item| T::from_py(&item)).collect();
        }
        if o.is_exact_instance_of::<PyTuple>() {
            let tuple = o.cast::<PyTuple>().map_err(|_| Why::Type)?;
            return tuple.iter().map(|item| T::from_py(&item)).collect();
        }
        Err(Why::Type)
    }
}

impl<K: FromPy + std::hash::Hash + Eq, V: FromPy> FromPy for IndexMap<K, V> {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        if !o.is_exact_instance_of::<PyDict>() {
            return Err(Why::Type);
        }
        let dict = o.cast::<PyDict>().map_err(|_| Why::Type)?;
        let mut map = IndexMap::with_capacity(dict.len());
        for (k, v) in dict.iter() {
            map.insert(K::from_py(&k)?, V::from_py(&v)?);
        }
        Ok(map)
    }
}

impl<T: FromPy + std::hash::Hash + Eq> FromPy for IndexSet<T> {
    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
        if o.is_exact_instance_of::<PySet>() {
            let set = o.cast::<PySet>().map_err(|_| Why::Type)?;
            return set.iter().map(|item| T::from_py(&item)).collect();
        }
        if o.is_exact_instance_of::<PyFrozenSet>() {
            let set = o.cast::<PyFrozenSet>().map_err(|_| Why::Type)?;
            return set.iter().map(|item| T::from_py(&item)).collect();
        }
        Err(Why::Type)
    }
}

macro_rules! tuple_from_py {
    ($len:expr; $($t:ident $i:tt),+) => {
        impl<$($t: FromPy),+> FromPy for ($($t,)+) {
            fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, Why> {
                if !o.is_exact_instance_of::<PyTuple>() {
                    return Err(Why::Type);
                }
                let tuple = o.cast::<PyTuple>().map_err(|_| Why::Type)?;
                if tuple.len() != $len {
                    return Err(Why::Type);
                }
                Ok(($($t::from_py(&tuple.get_item($i).map_err(|_| Why::Type)?)?,)+))
            }
        }
    };
}

tuple_from_py!(1; A 0);
tuple_from_py!(2; A 0, B 1);
tuple_from_py!(3; A 0, B 1, C 2);
tuple_from_py!(4; A 0, B 1, C 2, D 3);
tuple_from_py!(5; A 0, B 1, C 2, D 3, E 4);
tuple_from_py!(6; A 0, B 1, C 2, D 3, E 4, F 5);

impl ToPy for i64 {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(PyInt::new(py, *self).into_any())
    }
}

impl ToPy for f64 {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(PyFloat::new(py, *self).into_any())
    }
}

impl ToPy for bool {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(PyBool::new(py, *self).to_owned().into_any())
    }
}

impl ToPy for String {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(PyString::new(py, self).into_any())
    }
}

impl ToPy for () {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(py.None().into_bound(py))
    }
}

impl ToPy for Num {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match self {
            Num::Int(i) => i.to_py(py),
            Num::Float(x) => x.to_py(py),
        }
    }
}

impl<T: ToPy> ToPy for Option<T> {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match self {
            Some(value) => value.to_py(py),
            None => Ok(py.None().into_bound(py)),
        }
    }
}

impl<T: ToPy> ToPy for Vec<T> {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let items = self.iter().map(|item| item.to_py(py)).collect::<PyResult<Vec<_>>>()?;
        Ok(PyList::new(py, items)?.into_any())
    }
}

impl<K: ToPy, V: ToPy> ToPy for IndexMap<K, V> {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let dict = PyDict::new(py);
        for (k, v) in self {
            dict.set_item(k.to_py(py)?, v.to_py(py)?)?;
        }
        Ok(dict.into_any())
    }
}

impl<T: ToPy> ToPy for IndexSet<T> {
    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let set = PySet::empty(py)?;
        for item in self {
            set.add(item.to_py(py)?)?;
        }
        Ok(set.into_any())
    }
}

macro_rules! tuple_to_py {
    ($($t:ident $i:tt),+) => {
        impl<$($t: ToPy),+> ToPy for ($($t,)+) {
            fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
                let items = vec![$(self.$i.to_py(py)?),+];
                Ok(PyTuple::new(py, items)?.into_any())
            }
        }
    };
}

tuple_to_py!(A 0);
tuple_to_py!(A 0, B 1);
tuple_to_py!(A 0, B 1, C 2);
tuple_to_py!(A 0, B 1, C 2, D 3);
tuple_to_py!(A 0, B 1, C 2, D 3, E 4);
tuple_to_py!(A 0, B 1, C 2, D 3, E 4, F 5);

thread_local! {
    static LAST_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

static QUIET: Once = Once::new();

/// Panics of the core keep their message for the call's answer and print
/// nothing: the original Python program's stderr is what the cases see.
pub fn quiet_panics() {
    QUIET.call_once(|| {
        panic::set_hook(Box::new(|info| {
            let message = info
                .payload_as_str()
                .map(str::to_string)
                .unwrap_or_else(|| "Rust panic".to_string());
            LAST_PANIC.with(|last| *last.borrow_mut() = Some(message));
        }));
    });
}

/// Tells the core's runtime which Python 3 loaded this module (issue
/// #212). Only what its `sum` does with an int among floats depends on
/// that: 3.12 and 3.13 drop what such an addition rounds away, 3.14 keeps
/// it, and the runtime follows 3.14 until it is told. When the version
/// cannot be read, the runtime stays as it is.
pub fn follow_python(py: Python<'_>) {
    let minor = py
        .import("sys")
        .ok()
        .and_then(|sys| sys.getattr("version_info").ok())
        .and_then(|info| info.getattr("minor").ok())
        .and_then(|minor| minor.extract::<u32>().ok());
    if let Some(minor) = minor {
        partial_core::py::set_python_minor(minor);
    }
}

fn answer<'py>(py: Python<'py>, status: i64, value: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    Ok(PyTuple::new(py, [PyInt::new(py, status).into_any(), value])?.into_any())
}

/// Whether a panic message says an `int` left i64: the runtime's checked
/// operations, or Rust's own overflow checks on plain i64 arithmetic
/// (`attempt to multiply with overflow`; the bind crate builds with
/// `overflow-checks = true`).
fn left_i64(message: &str) -> bool {
    message == INT_OVERFLOW || (message.starts_with("attempt to ") && message.ends_with(" with overflow"))
}

/// `(2, why)`: the linking code calls the original Python function.
pub fn back<'py>(py: Python<'py>, why: Why) -> PyResult<Bound<'py, PyAny>> {
    answer(py, 2, PyString::new(py, why.as_str()).into_any())
}

/// Runs the core function: `(0, value)` for its value, `(1, (class,
/// message))` for an exception it ended in, `(2, "int-range")` when an
/// `int` left i64 on the way, `(3, message)` for any other panic, and
/// `(2, "record")` when its value could not become a Python value (a
/// record's class not registered): never a Python exception of rustport's
/// own into the program.
pub fn call<'py, T: ToPy>(
    py: Python<'py>,
    run: impl FnOnce() -> Result<T, (String, String)>,
) -> PyResult<Bound<'py, PyAny>> {
    LAST_PANIC.with(|last| *last.borrow_mut() = None);
    match panic::catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(value)) => match value.to_py(py) {
            Ok(value) => answer(py, 0, value),
            Err(_) => back(py, Why::Record),
        },
        Ok(Err((class, message))) => {
            let pair = PyTuple::new(
                py,
                [PyString::new(py, &class).into_any(), PyString::new(py, &message).into_any()],
            )?;
            answer(py, 1, pair.into_any())
        }
        Err(_) => {
            let message = LAST_PANIC
                .with(|last| last.borrow_mut().take())
                .unwrap_or_else(|| "Rust panic".to_string());
            if left_i64(&message) {
                back(py, Why::IntRange)
            } else {
                answer(py, 3, PyString::new(py, &message).into_any())
            }
        }
    }
}
