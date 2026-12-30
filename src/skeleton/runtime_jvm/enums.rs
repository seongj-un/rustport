//! `java.lang.Enum`.

use super::exceptions::{illegal_argument, null_pointer_message};
use super::{JString, Object, Text, Throwable, hash};

/// What an enum of the program implements. It is an [`Object`] by that: its
/// text is [`text`](Enum::text), `compareTo` goes by the order of the
/// constants, and its hash code changes from run to run.
pub trait Enum: Clone + 'static {
    /// The name of its class: `shop.Main$Color`.
    const CLASS: &'static str;

    /// `Color.values()`: the constants in the order they are written.
    fn values() -> Vec<Self>;

    /// `c.ordinal()`.
    fn ordinal(&self) -> i32;

    /// `c.name()`.
    fn name(&self) -> &'static str;

    /// `c.toString()`, for an enum that writes it.
    fn text(&self) -> JString {
        self.name().into()
    }
}

/// What `compareTo` says for `null`, which also tells an enum here.
pub(super) const NO_ENUM: &str = "Cannot invoke \"Object.getClass()\" because \"other\" is null";

impl<E: Enum> Object for E {
    fn class_name(&self) -> &str {
        E::CLASS
    }

    fn equals(&self, other: &E) -> bool {
        self.ordinal() == other.ordinal()
    }

    fn hash_code(&self) -> i32 {
        hash::varying(self.ordinal())
    }

    fn to_jstring(&self) -> JString {
        self.text()
    }

    fn compare_to(&self, other: &E) -> Option<i32> {
        Some(self.ordinal() - other.ordinal())
    }

    fn compared_to_null(&self) -> &'static str {
        NO_ENUM
    }

    fn same(&self, other: &E) -> bool {
        self.ordinal() == other.ordinal()
    }
}

/// `Color.valueOf(name)`: `IllegalArgumentException: No enum constant
/// shop.Main.Color.PINK`.
pub fn value_of<E: Enum>(name: impl Text) -> Result<E, Throwable> {
    let name = name.text();
    let name = name.ok_or_else(|| null_pointer_message("Name is null"))?;
    let mut constants = E::values().into_iter();
    constants.find(|x| name == x.name()).ok_or_else(|| {
        let class = E::CLASS.replace('$', ".");
        let message = JString::new("No enum constant ").concat(class);
        illegal_argument(message.concat(".").concat(name))
    })
}
