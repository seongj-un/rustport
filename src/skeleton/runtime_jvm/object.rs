//! What every object can do, and `java.lang.Object` itself as a value.

use std::any::Any;
use std::cell::Cell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use super::erased::{Erased, Family};
use super::{JString, array, character, double, float, hash};

/// What Java asks of an object: a class of the program, an element of a
/// collection, a key, a type parameter. A copy is the same object, or as
/// good as the same: a handle, or a value that never changes.
///
/// An exception that leaves one of these methods goes on with
/// [`or_throw`](super::OrThrow::or_throw), since they give no `Result`.
pub trait Object: Clone + 'static {
    /// Whether these methods run none of the program's code. The runtime
    /// saves some work with such elements.
    #[doc(hidden)]
    const PLAIN: bool = false;

    /// The name of a class of the program with type parameters. Rust has a
    /// type for every `Box<T>`, and Java one class: where the types differ
    /// and the classes do not, the runtime does not know the answer.
    #[doc(hidden)]
    const GENERIC: &'static str = "";

    /// `x.getClass().getName()`: `shop.Main$Row`.
    fn class_name(&self) -> &str;

    /// `x.equals(other)`.
    fn equals(&self, other: &Self) -> bool;

    /// The same for any object: a class that has an `equals` of the program
    /// asks it about an object of another class too.
    #[doc(hidden)]
    fn equals_v(&self, other: &V) -> bool {
        match other.seen_as() {
            Some(other) => self.equals(other),
            None => both_erased(self, other).is_some_and(|(a, b)| a.equals(&b)),
        }
    }

    /// Whether `equals` is code of the program, or that of a record which
    /// asks such code about what it holds. It need not say that an object
    /// equals itself, and it can tell how often it is asked.
    #[doc(hidden)]
    fn asks(&self) -> bool {
        false
    }

    /// `x.hashCode()`. One that changes from run to run comes from
    /// [`hash::identity`], so that the runtime knows it.
    fn hash_code(&self) -> i32;

    /// `x.toString()`.
    fn to_jstring(&self) -> JString;

    /// `x.compareTo(other)` for a class that is `Comparable`, `None` for the
    /// others.
    fn compare_to(&self, _other: &Self) -> Option<i32> {
        None
    }

    /// The same for any object, `None` for one that cannot be compared with
    /// this: a class below the one that has the method takes the others there.
    #[doc(hidden)]
    fn compare_v(&self, other: &V) -> Option<i32> {
        self.compare_to(other.seen_as()?)
    }

    /// `x == other` on two references: the same object. A class whose
    /// copies are handles of one object writes it; for a value that never
    /// changes it is [`equals`](Object::equals).
    fn same(&self, other: &Self) -> bool {
        let equal = self.equals(other);
        SAME_ASKED_EQUALS.set(true);
        equal
    }

    /// The object where the program has it as a `java.lang.Object`. An enum
    /// that stands for an interface gives the object inside
    /// (`Shape::Circle(c) => c.to_v()`), so that `v.downcast::<Circle>()`
    /// finds it.
    fn to_v(&self) -> V {
        V::Object(Rc::new(self.clone()))
    }

    /// Itself, for a collection, a map or an entry of the JDK.
    #[doc(hidden)]
    fn erased(&self) -> Option<Erased> {
        None
    }

    /// What `held` is as this type, for the types [`erased`](Object::erased)
    /// has something for.
    #[doc(hidden)]
    fn narrowed(_held: &Erased) -> Option<Self> {
        None
    }

    /// Whether this is `null`: `None`, or an `Object` that is.
    fn is_null(&self) -> bool {
        false
    }

    /// `null` where the type can hold it.
    #[doc(hidden)]
    fn null() -> Option<Self> {
        None
    }

    /// The message of the exception that `x.compareTo(null)` is in a class
    /// of the JDK.
    #[doc(hidden)]
    fn compared_to_null(&self) -> &'static str {
        ""
    }

    /// What an `Optional` holds.
    #[doc(hidden)]
    fn in_optional(&self) -> Option<V> {
        None
    }

    /// The text in `Arrays.deepToString`.
    #[doc(hidden)]
    fn deep_text(&self) -> JString {
        self.to_jstring()
    }

    /// Whether `Arrays.deepEquals` takes two elements for equal.
    #[doc(hidden)]
    fn deep_equals(&self, other: &Self) -> bool {
        self.equals(other)
    }
}

thread_local! {
    /// Whether the last `same` was that of a value: its `equals`.
    static SAME_ASKED_EQUALS: Cell<bool> = const { Cell::new(false) };
}

/// `x == y || x.equals(y)`, the question of most collections. A value has no
/// `==` of its own, and its `equals` is asked once: with twice at every
/// level, a tree of records would take twice as long for each level.
pub(super) fn same_or_equal<T: Object>(x: &T, y: &T) -> bool {
    if T::PLAIN {
        return x.equals(y);
    }
    SAME_ASKED_EQUALS.set(false);
    x.same(y) || !SAME_ASKED_EQUALS.get() && x.equals(y)
}

/// Whether nobody can tell `x` from `y`, which it equals: plain values and
/// one object. A value whose `==` asks its `equals` may have other parts.
pub(super) fn is_one<T: Object>(x: &T, y: &T) -> bool {
    if T::PLAIN {
        return x.equals(y);
    }
    SAME_ASKED_EQUALS.set(false);
    x.same(y) && !SAME_ASKED_EQUALS.get()
}

macro_rules! plain_object {
    ($($t:ty, $variant:ident, $class:literal $other:literal: $hash:expr, $text:expr, $compare:expr;)*) => {$(
        impl Object for $t {
            const PLAIN: bool = true;

            fn class_name(&self) -> &str {
                $class
            }

            fn equals(&self, other: &$t) -> bool {
                let compare: fn(&$t, &$t) -> i32 = $compare;
                compare(self, other) == 0
            }

            fn hash_code(&self) -> i32 {
                let hash: fn(&$t) -> i32 = $hash;
                hash(self)
            }

            fn to_jstring(&self) -> JString {
                let text: fn(&$t) -> JString = $text;
                text(self)
            }

            fn compare_to(&self, other: &$t) -> Option<i32> {
                let compare: fn(&$t, &$t) -> i32 = $compare;
                Some(compare(self, other))
            }

            fn to_v(&self) -> V {
                V::$variant(self.clone())
            }

            fn compared_to_null(&self) -> &'static str {
                concat!("Cannot read field \"value\" because \"", $other, "\" is null")
            }
        }
    )*};
}

plain_object! {
    bool, Bool, "java.lang.Boolean" "b":
        |b| hash::of_bool(*b), |b| b.to_string().into(), |a, b| a.cmp(b) as i32;
    i8, Byte, "java.lang.Byte" "anotherByte":
        |i| (*i).into(), |i| i.to_string().into(), |a, b| i32::from(*a) - i32::from(*b);
    i16, Short, "java.lang.Short" "anotherShort":
        |i| (*i).into(), |i| i.to_string().into(), |a, b| i32::from(*a) - i32::from(*b);
    u16, Char, "java.lang.Character" "anotherCharacter":
        |c| (*c).into(), |c| JString::from_units(&[*c]), |a, b| character::compare(*a, *b);
    i32, Int, "java.lang.Integer" "anotherInteger":
        |i| *i, |i| i.to_string().into(), |a, b| a.cmp(b) as i32;
    i64, Long, "java.lang.Long" "anotherLong":
        |i| hash::of_long(*i), |i| i.to_string().into(), |a, b| a.cmp(b) as i32;
    // `-0.0` is before `0.0`, and `NaN` is after all and equals itself.
    f32, Float, "java.lang.Float" "anotherFloat":
        |x| float::float_to_int_bits(*x), |x| float::to_string(*x), |a, b| float::compare(*a, *b);
    f64, Double, "java.lang.Double" "anotherDouble":
        |x| hash::of_double(*x), |x| double::to_string(*x), |a, b| double::compare(*a, *b);
    JString, Str, "java.lang.String" "anotherString":
        JString::hash_code, JString::clone, |a, b| JString::compare_to(a, b);
}

/// The value of a set's elements where a set is a map without values, and
/// what a `Func0<()>` gives.
impl Object for () {
    const PLAIN: bool = true;

    fn class_name(&self) -> &str {
        ""
    }

    fn equals(&self, _other: &()) -> bool {
        true
    }

    fn hash_code(&self) -> i32 {
        0
    }

    fn to_jstring(&self) -> JString {
        JString::default()
    }
}

/// `None` is `null`, and so is a `Some` of what is `null` itself (the `T?` of
/// a generic class used with `String?`): it equals only itself, its hash code
/// is 0, and its text is `null`. Natural order has no place for it.
impl<T: Object> Object for Option<T> {
    const PLAIN: bool = T::PLAIN;
    const GENERIC: &'static str = T::GENERIC;

    fn class_name(&self) -> &str {
        self.as_ref().map_or("", Object::class_name)
    }

    fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Some(a), Some(b)) => a.equals(b),
            // The object is asked, and says what it likes.
            (Some(a), None) if a.asks() => a.to_v().equals(&V::Null),
            _ => self.is_null() && other.is_null(),
        }
    }

    fn equals_v(&self, other: &V) -> bool {
        match self {
            Some(a) => a.equals_v(other),
            None => other.is_null(),
        }
    }

    fn asks(&self) -> bool {
        self.as_ref().is_some_and(Object::asks)
    }

    fn hash_code(&self) -> i32 {
        self.as_ref().map_or(0, Object::hash_code)
    }

    fn to_jstring(&self) -> JString {
        self.as_ref()
            .map_or_else(|| "null".into(), Object::to_jstring)
    }

    fn compare_to(&self, other: &Self) -> Option<i32> {
        self.as_ref()?.compare_to(other.as_ref()?)
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Some(a), Some(b)) => a.same(b),
            _ => self.is_null() && other.is_null(),
        }
    }

    fn is_null(&self) -> bool {
        self.as_ref().is_none_or(Object::is_null)
    }

    fn erased(&self) -> Option<Erased> {
        self.as_ref()?.erased()
    }

    fn in_optional(&self) -> Option<V> {
        self.as_ref()?.in_optional()
    }

    fn null() -> Option<Self> {
        Some(None)
    }

    fn compared_to_null(&self) -> &'static str {
        self.as_ref().map_or("", Object::compared_to_null)
    }

    fn deep_text(&self) -> JString {
        self.as_ref()
            .map_or_else(|| "null".into(), Object::deep_text)
    }

    fn deep_equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Some(a), Some(b)) => a.deep_equals(b),
            _ => self.equals(other),
        }
    }

    fn to_v(&self) -> V {
        self.as_ref().map_or(V::Null, Object::to_v)
    }
}

/// A value whose static type is `java.lang.Object`, and an argument of
/// `String.format`.
#[derive(Clone)]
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
    Object(Rc<dyn AnyObject>),
}

/// An [`Object`] of a type that is not known here.
pub trait AnyObject {
    fn class_of(&self) -> &str;
    fn equals_any(&self, other: &V) -> bool;
    fn asks_any(&self) -> bool;
    fn deep_equals_any(&self, other: &V) -> bool;
    fn same_any(&self, other: &V) -> bool;
    fn hash_of(&self) -> i32;
    fn text_of(&self) -> JString;
    fn compare_any(&self, other: &V) -> Option<i32>;
    fn compared_to_none(&self) -> &'static str;
    fn as_any(&self) -> &dyn Any;
    fn erased_any(&self) -> Option<Erased>;
    fn in_optional_any(&self) -> Option<V>;
}

impl<T: Object> AnyObject for T {
    fn class_of(&self) -> &str {
        self.class_name()
    }

    fn equals_any(&self, other: &V) -> bool {
        self.equals_v(other)
    }

    fn asks_any(&self) -> bool {
        self.asks()
    }

    fn deep_equals_any(&self, other: &V) -> bool {
        match other.as_any().and_then(|o| o.downcast_ref()) {
            Some(other) => self.deep_equals(other),
            // The JDK compares a `String[]` with an `Object[]`, and an `int[]`
            // with no other array: which of them these are is not known.
            None if self.class_name() == array::CLASS && other.class_name() == array::CLASS => {
                super::unsupported("deepEquals of two arrays with other elements")
            }
            None => self.equals_v(other),
        }
    }

    fn same_any(&self, other: &V) -> bool {
        match other.as_any().and_then(|o| o.downcast_ref()) {
            Some(other) => self.same(other),
            None => both_erased(self, other).is_some_and(|(a, b)| a.same(&b)),
        }
    }

    fn hash_of(&self) -> i32 {
        self.hash_code()
    }

    fn text_of(&self) -> JString {
        self.to_jstring()
    }

    fn compare_any(&self, other: &V) -> Option<i32> {
        self.compare_v(other)
    }

    fn compared_to_none(&self) -> &'static str {
        self.compared_to_null()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn erased_any(&self) -> Option<Erased> {
        self.erased()
    }

    fn in_optional_any(&self) -> Option<V> {
        self.in_optional()
    }
}

/// Whether the `equals` of `x` is code of the program, or comes to such code
/// in what a collection, a map, an entry or an `Optional` holds.
pub(super) fn asks_within(x: &V) -> bool {
    // What is found stays here: a new object could have the address of one
    // that is gone. A collection can hold itself, or one of them many times.
    let (mut found, mut seen) = (vec![x.clone()], HashSet::new());
    let mut at = 0;
    while let Some(x) = found.get(at).cloned() {
        at += 1;
        if let Some(x) = x.in_optional() {
            found.push(x);
        } else if x.asks() {
            return true;
        } else if let Some(held) = x.erased() {
            if seen.insert(held.address()) {
                let items = held.items().into_iter();
                let objects = items.flat_map(|(x, value)| [x, value]);
                found.extend(objects.filter(|x| matches!(x, V::Object(_))));
            }
        }
    }
    false
}

/// Whether the program can see which of two elements it has, where the order
/// of a comparator takes them for equal: they are two objects, and `equals`
/// says that they differ or is code of the program. The JDK asks neither of
/// them, so that code is not called.
pub(super) fn told_apart(a: &V, b: &V) -> bool {
    let (mut pairs, mut seen) = (vec![(a.clone(), b.clone())], HashSet::new());
    let mut at = 0;
    while let Some((x, y)) = pairs.get(at).cloned() {
        at += 1;
        if x.same(&y) {
            continue;
        }
        if let (Some(x), Some(y)) = (x.in_optional(), y.in_optional()) {
            pairs.push((x, y));
            continue;
        }
        let (held, other) = match (x.erased(), y.erased()) {
            _ if x.asks() => return true,
            (Some(held), Some(other)) => (held, other),
            _ if x.equals(&y) => continue,
            _ => return true,
        };
        if !seen.insert((held.address(), other.address())) {
            continue;
        }
        let family = held.family();
        if family != other.family() || held.size() != other.size() {
            return true;
        }
        let both = || held.items().into_iter().zip(other.items());
        match family {
            Family::Other => return true,
            Family::List | Family::Entry => {}
            // The same keys in another order are the same set or map.
            Family::Set | Family::Map if both().all(|(x, y)| x.0.same(&y.0)) => {}
            _ if asks_within(&x) || !x.equals(&y) => return true,
            _ => continue,
        }
        pairs.extend(both().flat_map(|(x, y)| [(x.0, y.0), (x.1, y.1)]));
    }
    false
}

fn both_erased(a: &impl Object, b: &V) -> Option<(Erased, Erased)> {
    Some((a.erased()?, b.erased()?))
}

/// `x == this` for an element `x` of a collection or a map that is `this`.
pub(super) fn is_held<T: Object>(x: &T, this: impl FnOnce() -> Option<Erased>) -> bool {
    let both = || Some((x.erased()?, this()?));
    !T::PLAIN && both().is_some_and(|(x, this)| x.same(&this))
}

impl V {
    /// `x instanceof T t` and `(T) x`: `None` when it is something else, or
    /// `null`. A collection is asked for as what it is an instance of (a
    /// `List`, not an `ArrayList`) and with its own type of elements: the
    /// program stops for another one.
    pub fn downcast<T: Object>(&self) -> Option<T> {
        match self.seen_as() {
            Some(x) => Some(T::clone(x)),
            None => T::narrowed(&self.object()?.erased_any()?),
        }
    }

    /// This as a `T`. The program stops for a `Box<String>` that is asked
    /// whether it is a `Box<Integer>`: in Java it is a `Box`.
    fn seen_as<T: Object>(&self) -> Option<&T> {
        let found = self.as_any()?.downcast_ref();
        if found.is_none() && !T::GENERIC.is_empty() && self.class_name() == T::GENERIC {
            let arguments = match T::GENERIC {
                "an array" => "elements",
                _ => "type arguments",
            };
            super::unsupported(&format!("{} with other {arguments}", T::GENERIC));
        }
        found
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self.object()?.as_any())
    }

    fn object(&self) -> Option<&dyn AnyObject> {
        Some(match self {
            V::Null => return None,
            V::Bool(b) => b,
            V::Byte(i) => i,
            V::Short(i) => i,
            V::Char(c) => c,
            V::Int(i) => i,
            V::Long(i) => i,
            V::Float(x) => x,
            V::Double(x) => x,
            V::Str(s) => s,
            V::Object(o) => &**o,
        })
    }

    /// The hash code where the program shows it (`%h`): one that changes
    /// from run to run stops the program.
    pub(super) fn shown_hash_code(&self) -> i32 {
        let (hash, varies) = hash::of_key(self);
        if varies {
            super::unsupported(
                &("the hash code of a ".to_string()
                    + self.class_name()
                    + ", which changes from run to run,"),
            );
        }
        hash
    }
}

impl Object for V {
    fn class_name(&self) -> &str {
        self.object().map_or("", AnyObject::class_of)
    }

    fn equals(&self, other: &V) -> bool {
        match self.object() {
            Some(object) => object.equals_any(other),
            None => other.is_null(),
        }
    }

    fn equals_v(&self, other: &V) -> bool {
        self.equals(other)
    }

    fn asks(&self) -> bool {
        self.object().is_some_and(AnyObject::asks_any)
    }

    fn hash_code(&self) -> i32 {
        self.object().map_or(0, AnyObject::hash_of)
    }

    fn to_jstring(&self) -> JString {
        self.object()
            .map_or_else(|| "null".into(), AnyObject::text_of)
    }

    fn compare_to(&self, other: &V) -> Option<i32> {
        self.object()?.compare_any(other)
    }

    fn same(&self, other: &V) -> bool {
        match self.object() {
            Some(object) => object.same_any(other),
            None => other.is_null(),
        }
    }

    fn deep_equals(&self, other: &V) -> bool {
        match self.object() {
            Some(object) => object.deep_equals_any(other),
            None => other.is_null(),
        }
    }

    fn is_null(&self) -> bool {
        matches!(self, V::Null)
    }

    fn erased(&self) -> Option<Erased> {
        self.object()?.erased_any()
    }

    fn in_optional(&self) -> Option<V> {
        self.object()?.in_optional_any()
    }

    fn null() -> Option<V> {
        Some(V::Null)
    }

    fn compared_to_null(&self) -> &'static str {
        self.object().map_or("", AnyObject::compared_to_none)
    }

    fn to_v(&self) -> V {
        self.clone()
    }
}

impl fmt::Debug for V {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?}", self.class_name(), self.to_jstring())
    }
}

/// What a method of Java that takes any value takes: every [`Object`], and
/// a Rust string.
///
/// The macros call its method on whatever they get, where a method of the
/// program with the same name would be called instead: the rules for Java
/// give no method this name.
pub trait Value {
    fn to_value_v(&self) -> V;
}

impl<T: Object> Value for T {
    fn to_value_v(&self) -> V {
        self.to_v()
    }
}

impl Value for str {
    fn to_value_v(&self) -> V {
        V::Str(self.into())
    }
}

impl Value for String {
    fn to_value_v(&self) -> V {
        V::Str(self.into())
    }
}

/// `Object.toString()` of a class that does not define it: the class and a
/// number that changes from run to run, so it stops the program.
pub fn identity_text(class: &str) -> JString {
    super::unsupported(&("the text of a ".to_string() + class + ", which has no toString(),"))
}

/// The methods of [`Object`] for a handle that equals only itself.
macro_rules! identity_methods {
    ($class:expr) => {
        fn class_name(&self) -> &str {
            $class
        }

        fn equals(&self, other: &Self) -> bool {
            self.same(other)
        }

        fn hash_code(&self) -> i32 {
            super::hash::identity(&self.0)
        }

        fn same(&self, other: &Self) -> bool {
            // The method of the handle itself.
            self.same(other)
        }
    };
}
pub(super) use identity_methods;

/// [`Object`] and `Debug` for a handle that equals only itself, whose class
/// `$class` finds.
macro_rules! identity_object {
    ($t:ident, $class:expr) => {
        impl super::Object for $t {
            fn class_name(&self) -> &str {
                let class: fn(&$t) -> &'static str = $class;
                class(self)
            }

            fn equals(&self, other: &$t) -> bool {
                self.same(other)
            }

            fn hash_code(&self) -> i32 {
                super::hash::identity(&self.0)
            }

            fn same(&self, other: &$t) -> bool {
                // The method of the handle itself.
                self.same(other)
            }

            fn to_jstring(&self) -> super::JString {
                super::identity_text(self.class_name())
            }
        }

        impl std::fmt::Debug for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($t)).finish_non_exhaustive()
            }
        }
    };
}
pub(super) use identity_object;
