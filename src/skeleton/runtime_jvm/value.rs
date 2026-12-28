//! A Java value of any type, for `String.format`, `+` on strings and
//! `String.valueOf`.

use super::{JString, Throwable, character, double, float, hash};

/// A value as Java's `Object` parameters take it: what it is, its text and
/// its hash code.
#[derive(Debug, Clone)]
pub enum V {
    Null,
    Bool(bool),
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Str(JString),
    /// Any other object.
    Object {
        /// `getClass().getName()`.
        class: String,
        /// `toString()`.
        text: JString,
        /// `hashCode()`; `None` for a class that does not define one, whose
        /// hash code changes with every run.
        hash: Option<i32>,
    },
}

impl V {
    /// An object of the class `class`, with what its `toString()` and
    /// `hashCode()` give.
    pub fn object(class: &str, text: impl Into<JString>, hash: Option<i32>) -> V {
        V::Object {
            class: class.to_string(),
            text: text.into(),
            hash,
        }
    }

    /// `String.valueOf(x)`: `null` for `null`.
    pub fn text(&self) -> JString {
        match self {
            V::Null => "null".into(),
            V::Bool(b) => b.to_string().into(),
            V::Byte(i) => i.to_string().into(),
            V::Short(i) => i.to_string().into(),
            V::Char(c) => JString::from_units(&[*c]),
            V::Int(i) => i.to_string().into(),
            V::Long(i) => i.to_string().into(),
            V::Float(x) => float::to_string(*x),
            V::Double(x) => double::to_string(*x),
            V::Str(s) => s.clone(),
            V::Object { text, .. } => text.clone(),
        }
    }

    /// `Objects.hashCode(x)`: 0 for `null`. A class without its own
    /// `hashCode()` stops the program: its hash changes with every run.
    pub fn hash_code(&self) -> i32 {
        match self {
            V::Null => 0,
            V::Bool(b) => hash::of_bool(*b),
            V::Byte(i) => (*i).into(),
            V::Short(i) => (*i).into(),
            V::Char(c) => (*c).into(),
            V::Int(i) => *i,
            V::Long(i) => hash::of_long(*i),
            V::Float(x) => float::float_to_int_bits(*x),
            V::Double(x) => hash::of_long(double::double_to_long_bits(*x)),
            V::Str(s) => s.hash_code(),
            V::Object {
                hash: Some(hash), ..
            } => *hash,
            V::Object { class, .. } => {
                super::unsupported(&("the hash code of a ".to_string() + class))
            }
        }
    }

    /// `x.getClass().getName()`; empty for `null`.
    pub fn class_name(&self) -> &str {
        match self {
            V::Null => "",
            V::Bool(_) => "java.lang.Boolean",
            V::Byte(_) => "java.lang.Byte",
            V::Short(_) => "java.lang.Short",
            V::Char(_) => "java.lang.Character",
            V::Int(_) => "java.lang.Integer",
            V::Long(_) => "java.lang.Long",
            V::Float(_) => "java.lang.Float",
            V::Double(_) => "java.lang.Double",
            V::Str(_) => "java.lang.String",
            V::Object { class, .. } => class,
        }
    }
}

/// What a Rust value is in Java.
pub trait Value {
    fn value(&self) -> V;
}

macro_rules! value {
    ($($t:ty => $variant:ident),*) => {$(
        impl Value for $t {
            fn value(&self) -> V {
                V::$variant(*self)
            }
        }
    )*};
}

value!(bool => Bool, i8 => Byte, i16 => Short, u16 => Char, i32 => Int, i64 => Long, f32 => Float, f64 => Double);

impl Value for str {
    fn value(&self) -> V {
        V::Str(self.into())
    }
}

impl Value for String {
    fn value(&self) -> V {
        V::Str(self.into())
    }
}

impl Value for JString {
    fn value(&self) -> V {
        V::Str(self.clone())
    }
}

impl Value for Throwable {
    fn value(&self) -> V {
        V::object(self.class_name(), self.to_jstring(), None)
    }
}

impl Value for V {
    fn value(&self) -> V {
        self.clone()
    }
}

/// `None` is `null`.
impl<T: Value> Value for Option<T> {
    fn value(&self) -> V {
        self.as_ref().map_or(V::Null, Value::value)
    }
}

impl<T: Value + ?Sized> Value for &T {
    fn value(&self) -> V {
        (**self).value()
    }
}

/// `Character.toString` of a code point known to be one.
pub(super) fn code_point_text(code: i32) -> Option<JString> {
    character::to_string(code).ok()
}
