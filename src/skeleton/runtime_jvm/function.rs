//! `java.util.function`: a lambda or method reference as a value.

use std::rc::Rc;

use super::{JString, Object, Throwable, hash, identity_text};

/// `Supplier<R>`, `Runnable` (`Func0<()>`) and the others without an
/// argument: `Rc::new(|| Ok(1))`, called as `f()?`.
pub type Func0<R> = Rc<dyn Fn() -> Result<R, Throwable>>;

/// `Function<A, R>`, `Predicate<A>` (`Func1<A, bool>`), `Consumer<A>`
/// (`Func1<A, ()>`) and the others with one argument. A method of the
/// runtime that takes a closure takes `&*f`.
pub type Func1<A, R> = Rc<dyn Fn(A) -> Result<R, Throwable>>;

/// `BiFunction<A, B, R>`, `BinaryOperator<A>` (`Func2<A, A, A>`) and the
/// others with two arguments.
pub type Func2<A, B, R> = Rc<dyn Fn(A, B) -> Result<R, Throwable>>;

macro_rules! function {
    ($($name:ident<$($p:ident),*>;)*) => {$(
        /// A function equals only itself.
        impl<$($p: 'static),*> Object for $name<$($p),*> {
            fn class_name(&self) -> &str {
                "a lambda"
            }

            fn equals(&self, other: &Self) -> bool {
                Rc::ptr_eq(self, other)
            }

            fn hash_code(&self) -> i32 {
                hash::identity(self)
            }

            fn to_jstring(&self) -> JString {
                identity_text(self.class_name())
            }
        }
    )*};
}

function! {
    Func0<R>;
    Func1<A, R>;
    Func2<A, B, R>;
}
