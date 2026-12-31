//! `java.util.Optional`.

use super::erased::Erased;
use super::exceptions::null_pointer;
use super::map::not_null;
use super::{JString, Object, Stream, Throwable};

/// An `Optional<T>`: a value that never changes.
#[derive(Debug, Clone)]
pub struct Optional<T>(Option<T>);

impl<T: Object> Optional<T> {
    /// `Optional.of(x)`.
    pub fn of(x: T) -> Optional<T> {
        if x.is_null() {
            null_pointer();
        }
        Optional(Some(x))
    }

    /// `Optional.ofNullable(x)`: empty for `null`.
    pub fn of_nullable(x: Option<T>) -> Optional<T> {
        Optional(not_null(x))
    }

    /// `Optional.empty()`.
    pub fn empty() -> Optional<T> {
        Optional(None)
    }

    /// `o.isPresent()`.
    pub fn is_present(&self) -> bool {
        self.0.is_some()
    }

    /// `o.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// `o.get()`: `NoSuchElementException: No value present`.
    pub fn get(&self) -> Result<T, Throwable> {
        self.or_else_throw()
    }

    /// `o.orElseThrow()`: `NoSuchElementException: No value present`.
    pub fn or_else_throw(&self) -> Result<T, Throwable> {
        self.0
            .clone()
            .ok_or_else(|| Throwable::new("java.util.NoSuchElementException", "No value present"))
    }

    /// `o.orElseThrow(make)`: `o.or_else_throw_with(|| Ok(e))?`.
    pub fn or_else_throw_with(
        &self,
        make: impl FnOnce() -> Result<Throwable, Throwable>,
    ) -> Result<T, Throwable> {
        match &self.0 {
            Some(x) => Ok(x.clone()),
            None => Err(make()?),
        }
    }

    /// `o.orElse(other)`. Where `other` may be `null`, `o.into_option()`.
    pub fn or_else(&self, other: T) -> T {
        self.0.clone().unwrap_or(other)
    }

    /// `o.orElseGet(make)`.
    pub fn or_else_get(&self, make: impl FnOnce() -> Result<T, Throwable>) -> Result<T, Throwable> {
        match &self.0 {
            Some(x) => Ok(x.clone()),
            None => make(),
        }
    }

    /// `o.orElse(null)`.
    pub fn into_option(self) -> Option<T> {
        self.0
    }

    /// `o.ifPresent(action)`.
    pub fn if_present(
        &self,
        action: impl FnOnce(T) -> Result<(), Throwable>,
    ) -> Result<(), Throwable> {
        self.if_present_or_else(action, || Ok(()))
    }

    /// `o.ifPresentOrElse(action, other)`.
    pub fn if_present_or_else(
        &self,
        action: impl FnOnce(T) -> Result<(), Throwable>,
        other: impl FnOnce() -> Result<(), Throwable>,
    ) -> Result<(), Throwable> {
        match &self.0 {
            Some(x) => action(x.clone()),
            None => other(),
        }
    }

    /// `o.map(change)`: empty when `change` gives `None` (Java's `null`).
    /// A `change` that gives an `Option` needs the type of the result:
    /// `let name: Optional<JString> = o.map(|p| Ok(p.name()))?;`.
    pub fn map<U: Object, R: Into<Option<U>>>(
        &self,
        change: impl FnOnce(T) -> Result<R, Throwable>,
    ) -> Result<Optional<U>, Throwable> {
        match &self.0 {
            Some(x) => Ok(Optional::of_nullable(change(x.clone())?.into())),
            None => Ok(Optional(None)),
        }
    }

    /// `o.flatMap(change)`.
    pub fn flat_map<U: Object>(
        &self,
        change: impl FnOnce(T) -> Result<Optional<U>, Throwable>,
    ) -> Result<Optional<U>, Throwable> {
        match &self.0 {
            Some(x) => change(x.clone()),
            None => Ok(Optional(None)),
        }
    }

    /// `o.filter(test)`.
    pub fn filter(
        &self,
        test: impl FnOnce(T) -> Result<bool, Throwable>,
    ) -> Result<Optional<T>, Throwable> {
        match &self.0 {
            Some(x) if !test(x.clone())? => Ok(Optional(None)),
            _ => Ok(self.clone()),
        }
    }

    /// `o.stream()`: of the value, or empty.
    pub fn stream(&self) -> Stream<'static, T> {
        Stream::of(self.0.clone())
    }

    /// `o.or(make)`.
    pub fn or(
        &self,
        make: impl FnOnce() -> Result<Optional<T>, Throwable>,
    ) -> Result<Optional<T>, Throwable> {
        if self.is_present() {
            Ok(self.clone())
        } else {
            make()
        }
    }
}

/// `Optional[x]` or `Optional.empty`, equal when the values are.
impl<T: Object> Object for Optional<T> {
    fn class_name(&self) -> &str {
        "java.util.Optional"
    }

    fn equals(&self, other: &Optional<T>) -> bool {
        super::objects::equals(&self.0, &other.0)
    }

    fn asks(&self) -> bool {
        super::object::asks_within(&self.0.to_v())
    }

    fn erased(&self) -> Option<Erased> {
        Erased::optional(self.clone())
    }

    /// Of the same value: an `equals` of the program can take others for it.
    fn same(&self, other: &Optional<T>) -> bool {
        self.0.same(&other.0)
    }

    fn hash_code(&self) -> i32 {
        self.0.hash_code()
    }

    fn to_jstring(&self) -> JString {
        match &self.0 {
            Some(x) => JString::new("Optional[").concat(x.to_jstring()).concat("]"),
            None => "Optional.empty".into(),
        }
    }
}
