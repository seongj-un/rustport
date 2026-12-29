//! `java.util.OptionalInt`, and what the other two do in the same way.

use super::{JString, Object, Throwable};

/// An optional number, which never changes.
macro_rules! optional_number {
    ($optional:ident, $t:ty, $get:ident, $java:literal) => {
        #[doc = concat!("An `", stringify!($optional), "`: a value that never changes.")]
        #[derive(Debug, Clone, Copy)]
        pub struct $optional(Option<$t>);

        impl From<Option<$t>> for $optional {
            fn from(x: Option<$t>) -> $optional {
                $optional(x)
            }
        }

        impl $optional {
            /// `of(x)`.
            pub fn of(x: $t) -> $optional {
                $optional(Some(x))
            }

            /// `empty()`.
            pub fn empty() -> $optional {
                $optional(None)
            }

            /// `o.isPresent()`.
            pub fn is_present(&self) -> bool {
                self.0.is_some()
            }

            /// `o.isEmpty()`.
            pub fn is_empty(&self) -> bool {
                self.0.is_none()
            }

            #[doc = concat!("`o.", $java, "()`: `NoSuchElementException: No value present`.")]
            pub fn $get(&self) -> Result<$t, Throwable> {
                self.or_else_throw()
            }

            /// `o.orElseThrow()`: `NoSuchElementException: No value present`.
            pub fn or_else_throw(&self) -> Result<$t, Throwable> {
                self.or_else_throw_with(|| {
                    let class = "java.util.NoSuchElementException";
                    Ok(Throwable::new(class, "No value present"))
                })
            }

            /// `o.orElseThrow(make)`: `o.or_else_throw_with(|| Ok(e))?`.
            pub fn or_else_throw_with(
                &self,
                make: impl FnOnce() -> Result<Throwable, Throwable>,
            ) -> Result<$t, Throwable> {
                match self.0 {
                    Some(x) => Ok(x),
                    None => Err(make()?),
                }
            }

            /// `o.orElse(other)`.
            pub fn or_else(&self, other: $t) -> $t {
                self.0.unwrap_or(other)
            }

            /// `o.orElseGet(make)`.
            pub fn or_else_get(
                &self,
                make: impl FnOnce() -> Result<$t, Throwable>,
            ) -> Result<$t, Throwable> {
                self.0.map_or_else(make, Ok)
            }

            /// `o.ifPresent(action)`.
            pub fn if_present(
                &self,
                action: impl FnOnce($t) -> Result<(), Throwable>,
            ) -> Result<(), Throwable> {
                self.if_present_or_else(action, || Ok(()))
            }

            /// `o.ifPresentOrElse(action, other)`.
            pub fn if_present_or_else(
                &self,
                action: impl FnOnce($t) -> Result<(), Throwable>,
                other: impl FnOnce() -> Result<(), Throwable>,
            ) -> Result<(), Throwable> {
                self.0.map_or_else(other, action)
            }
        }

        #[doc = concat!("`", stringify!($optional), "[3]` or `", stringify!($optional), ".empty`.")]
        impl Object for $optional {
            fn class_name(&self) -> &str {
                concat!("java.util.", stringify!($optional))
            }

            fn equals(&self, other: &$optional) -> bool {
                self.0.equals(&other.0)
            }

            fn hash_code(&self) -> i32 {
                self.0.hash_code()
            }

            fn to_jstring(&self) -> JString {
                let name = JString::new(stringify!($optional));
                match self.0 {
                    Some(x) => name.concat("[").concat(x.to_jstring()).concat("]"),
                    None => name.concat(".empty"),
                }
            }
        }
    };
}
pub(super) use optional_number;

optional_number!(OptionalInt, i32, get_as_int, "getAsInt");
