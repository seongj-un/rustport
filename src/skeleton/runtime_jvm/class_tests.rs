//! The parts of the runtime that hold the program's classes: fields,
//! class initialisation, and exceptions with fields. The texts are what JDK
//! 25 printed for the same program.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::runtime_jvm_tests as jvm;
use jvm::{ClassInit, Constants, Field, OrThrow as _, Static, Throwable};

fn stopped(f: impl FnOnce()) -> String {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    *caught.unwrap_err().downcast::<String>().unwrap()
}

#[test]
fn every_handle_sees_a_field_change() {
    let field = Rc::new(Field::new(1));
    let other = field.clone();
    other.set(field.get() + 1);
    assert_eq!(field.get(), 2);
    let made = Static::new(0);
    made.set(made.get() + 5);
    assert_eq!(made.get(), 5);
}

/// `T?` of a generic class whose `T` is a `String?`.
#[test]
fn null_is_one_value_however_deep_it_is() {
    use jvm::Object;
    let (outer, inner): (Option<Option<i32>>, Option<Option<i32>>) = (None, Some(None));
    let one = Some(Some(1));
    assert_eq!(
        [&outer, &inner, &one].map(|x| (x.is_null(), x.hash_code())),
        [(true, 0), (true, 0), (false, 1)]
    );
    assert!(outer.equals(&inner) && inner.equals(&outer) && outer.same(&inner));
    assert!(!one.equals(&inner) && !inner.equals(&one) && !one.same(&outer));
    assert_eq!(inner.to_jstring().to_string(), "null");
}

#[test]
fn a_static_field_without_a_value_stops_the_program() {
    let field: Static<i32> = Static::unset();
    assert_eq!(
        stopped(|| {
            field.get();
        }),
        "a static field read before it has its first value is outside rustport's JVM runtime"
    );
    field.set(3);
    assert_eq!(field.get(), 3);
}

#[test]
fn a_constant_has_the_fields_made_for_it() {
    let all = Constants::new();
    all.push("a");
    assert_eq!(*all.get(0), "a");
    assert_eq!(
        stopped(|| {
            all.get(1);
        }),
        "an enum constant used before it is made is outside rustport's JVM runtime"
    );
    all.push("b");
    assert_eq!((*all.get(0), *all.get(1)), ("a", "b"));
}

#[test]
fn a_class_is_initialised_once_and_its_own_uses_go_on() {
    let class = ClassInit::new("Main");
    let runs = Cell::new(0);
    let init = || {
        class.run(|| panic!("the initialiser runs in itself"));
        runs.set(runs.get() + 1);
        Ok(())
    };
    class.run(init);
    class.run(init);
    assert_eq!(runs.get(), 1);
}

fn show(e: &Throwable) -> String {
    let cause = e.get_cause().map_or("null".into(), |c| c.to_jstring());
    format!("{} / {cause}", e.to_jstring())
}

#[test]
fn a_failed_initialiser_is_told_as_java_does() {
    let boom = |class: &str, text: Option<&str>| match text {
        Some(text) => Throwable::new(class, text),
        None => Throwable::without_message(class),
    };
    for (name, e, first, later) in [
        (
            "Main$Bad",
            boom("java.lang.IllegalStateException", Some("no")),
            "java.lang.ExceptionInInitializerError / java.lang.IllegalStateException: no",
            "java.lang.NoClassDefFoundError: Could not initialize class Main$Bad / java.lang.ExceptionInInitializerError: Exception java.lang.IllegalStateException: no [in thread \"main\"]",
        ),
        (
            "Main$Worse",
            boom("java.lang.AssertionError", None),
            "java.lang.AssertionError / null",
            "java.lang.NoClassDefFoundError: Could not initialize class Main$Worse / java.lang.ExceptionInInitializerError: Exception java.lang.AssertionError [in thread \"main\"]",
        ),
    ] {
        let class = ClassInit::new(name);
        let use_it = |e: &Throwable| {
            let result = jvm::attempt(|| {
                class.run(|| Err(e.clone()));
                Ok(())
            });
            show(&result.unwrap_err())
        };
        assert_eq!(use_it(&e), first);
        assert_eq!(use_it(&e), later);
        assert_eq!(use_it(&e), later);
    }
}

/// An exception of a class with fields keeps them as a `Throwable`, and the
/// ones of the class above it.
#[test]
fn an_exception_carries_the_fields_of_its_classes() {
    struct Above(i32);
    struct Below(RefCell<String>);
    let e = Throwable::new("java.lang.RuntimeException", "m")
        .declared_as(&["App"])
        .with_fields(Rc::new(Above(7)));
    assert!(e.fields::<Below>().is_none());
    let e = e
        .declared_as(&["NotFound"])
        .with_fields(Rc::new(Below(RefCell::new("k".into()))));
    let copy = e.clone();
    copy.fields::<Below>().unwrap().0.replace("changed".into());
    assert_eq!(*e.fields::<Below>().unwrap().0.borrow(), "changed");
    assert_eq!(e.fields::<Above>().unwrap().0, 7);
    assert_eq!(e.to_jstring(), "NotFound: m");
    assert!(e.is_instance("App") && e.is_instance("java.lang.Exception"));
    assert!(Err::<(), _>(e.clone()).is_err());
    let thrown = jvm::attempt(|| -> Result<(), Throwable> {
        Err::<(), _>(e.clone()).or_throw();
        Ok(())
    });
    assert_eq!(thrown.unwrap_err().fields::<Above>().unwrap().0, 7);
}

/// `class Missing extends NoSuchFileException` with a field: the exception
/// keeps the file and the reason as well as the fields.
#[test]
fn an_exception_with_fields_keeps_its_file() {
    struct Tries(i32);
    let class = "java.nio.file.NoSuchFileException";
    let e = Throwable::for_files(class, "a.txt", None::<&str>, "gone")
        .declared_as(&["Base"])
        .with_fields(Rc::new(Tries(3)))
        .declared_as(&["Missing"]);
    assert_eq!(e.get_file().unwrap(), "a.txt");
    assert_eq!(e.get_reason().unwrap(), "gone");
    assert_eq!(e.fields::<Tries>().unwrap().0, 3);
    assert_eq!(e.to_jstring(), "Missing: a.txt: gone");
}
