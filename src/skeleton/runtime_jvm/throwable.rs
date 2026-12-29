//! `java.lang.Throwable` as a value.

use std::any::Any;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use super::{Array, JString, Object, Text, hash, tables};

/// A thrown Java exception. Copies are the same exception, as Java's
/// references are, and `==` tells whether two are.
#[derive(Clone)]
pub struct Throwable(Rc<Inner>);

struct Inner {
    /// The full names of the class and, for one of the program, of its
    /// superclasses up to the first of the JDK.
    classes: Vec<String>,
    message: Option<JString>,
    cause: Option<Throwable>,
    suppressed: RefCell<Vec<Throwable>>,
    /// What [`for_files`](Throwable::for_files) was given.
    files: Option<Files>,
    /// The fields of the program's classes among `classes`.
    fields: RefCell<Vec<Rc<dyn Any>>>,
}

/// The file and the reason of a `FileSystemException`.
type Files = (Option<JString>, Option<JString>);

/// Lets go of the causes one after another: a program that wraps an
/// exception at every try makes a chain too long for a call for each.
impl Drop for Inner {
    fn drop(&mut self) {
        let mut rest = std::mem::take(self.suppressed.get_mut());
        rest.extend(self.cause.take());
        while let Some(next) = rest.pop() {
            if let Ok(mut inner) = Rc::try_unwrap(next.0) {
                rest.append(inner.suppressed.get_mut());
                rest.extend(inner.cause.take());
            }
        }
    }
}

impl Throwable {
    /// `new X(message)` for the exception class `class` of the JDK, by its
    /// full name (`"java.lang.IllegalStateException"`). A `None` is the
    /// message `null`.
    pub fn new(class: &str, message: impl Text) -> Throwable {
        Throwable::build(vec![class.to_string()], message.text(), None)
    }

    /// `new X()`: its message is `null`.
    pub fn without_message(class: &str) -> Throwable {
        Throwable::build(vec![class.to_string()], None, None)
    }

    /// `new X(cause)`: the message is what `cause.toString()` gives.
    pub fn from_cause(class: &str, cause: impl Into<Option<Throwable>>) -> Throwable {
        let cause = cause.into();
        let message = cause.as_ref().map(Throwable::to_jstring);
        Throwable::build(vec![class.to_string()], message, cause)
    }

    /// `new X(message, cause)`: `Throwable::new(class, message)
    /// .with_cause(cause)`.
    pub fn with_cause(self, cause: impl Into<Option<Throwable>>) -> Throwable {
        Throwable::build(self.0.classes.clone(), self.0.message.clone(), cause.into())
            .about(self.0.files.clone())
    }

    /// `new X(file, other, reason)` for `java.nio.file.FileSystemException`
    /// and its subclasses, such as `NoSuchFileException`; `new X(file)` is
    /// [`new`](Throwable::new).
    pub fn for_files(
        class: &str,
        file: impl Text,
        other: impl Text,
        reason: impl Text,
    ) -> Throwable {
        let (file, other, reason) = (file.text(), other.text(), reason.text());
        let mut message = file.clone();
        if let Some(other) = &other {
            message = Some(message.unwrap_or_default().concat(" -> ").concat(other));
        }
        if let Some(reason) = &reason {
            let before = message.map(|m| m.concat(": ")).unwrap_or_default();
            message = Some(before.concat(reason));
        }
        Throwable::build(vec![class.to_string()], message, None).about(Some((file, reason)))
    }

    /// `e.getFile()` of a `FileSystemException`.
    pub fn get_file(&self) -> Option<JString> {
        match &self.0.files {
            Some((file, _)) => file.clone(),
            None => self.get_message(),
        }
    }

    /// `e.getReason()` of a `FileSystemException`.
    pub fn get_reason(&self) -> Option<JString> {
        self.0.files.as_ref().and_then(|(_, reason)| reason.clone())
    }

    fn about(mut self, files: Option<Files>) -> Throwable {
        // It is new: there is no other handle yet.
        if let Some(inner) = Rc::get_mut(&mut self.0) {
            inner.files = files;
        }
        self
    }

    /// The exception as one of the program's own: `classes` are the names of
    /// its class and of the superclasses that are the program's too, and
    /// `self` is what the constructor of the JDK's class made. For `class
    /// NotFound extends AppException` and `class AppException extends
    /// RuntimeException` it is `Throwable::new("java.lang.RuntimeException",
    /// message).declared_as(&["NotFound", "AppException"])`.
    pub fn declared_as(self, classes: &[&str]) -> Throwable {
        let mut all: Vec<String> = classes.iter().map(|c| c.to_string()).collect();
        all.extend_from_slice(&self.0.classes);
        let made = Throwable::build(all, self.0.message.clone(), self.0.cause.clone())
            .about(self.0.files.clone());
        made.0.fields.replace(self.0.fields.borrow().clone());
        made
    }

    /// The exception with the fields that one of its classes declares. Each
    /// class has a type of its own for them.
    pub fn with_fields<T: 'static>(self, fields: Rc<T>) -> Throwable {
        self.0.fields.borrow_mut().push(fields);
        self
    }

    /// What [`with_fields`](Throwable::with_fields) gave it for the class
    /// whose fields are a `T`.
    pub fn fields<T: 'static>(&self) -> Option<Rc<T>> {
        let all = self.0.fields.borrow();
        all.iter().find_map(|f| f.clone().downcast().ok())
    }

    fn build(
        classes: Vec<String>,
        message: Option<JString>,
        cause: Option<Throwable>,
    ) -> Throwable {
        Throwable(Rc::new(Inner {
            classes,
            message,
            cause,
            suppressed: RefCell::default(),
            files: None,
            fields: RefCell::default(),
        }))
    }

    /// `e == other`: the same exception.
    pub fn same(&self, other: &Throwable) -> bool {
        self == other
    }

    /// `e.getClass().getName()`.
    pub fn class_name(&self) -> &str {
        &self.0.classes[0]
    }

    /// `e instanceof X`, and so whether `catch (X e)` catches it: `class` is
    /// the full name of the class, or its name in the program.
    ///
    /// The superclasses are known for the exceptions of the JDK's usual
    /// packages (`java.lang`, `java.util`, `java.io` and others). Another
    /// one stops the program with a message.
    pub fn is_instance(&self, class: &str) -> bool {
        let mut at = "";
        for own in &self.0.classes {
            if own == class {
                return true;
            }
            at = own;
        }
        while at != "java.lang.Throwable" {
            let Ok(i) = tables::EXCEPTIONS.binary_search_by_key(&at, |e| e.0) else {
                super::unsupported(&format!("the superclass of {at}"));
            };
            at = tables::EXCEPTIONS[i].1;
            if at == class {
                return true;
            }
        }
        false
    }

    /// `e.getMessage()`.
    pub fn get_message(&self) -> Option<JString> {
        self.0.message.clone()
    }

    /// `e.getCause()`.
    pub fn get_cause(&self) -> Option<Throwable> {
        self.0.cause.clone()
    }

    /// `e.addSuppressed(other)`, which `try` with resources does when a
    /// `close()` throws too: `IllegalArgumentException` for `e` itself.
    pub fn add_suppressed(&self, other: &Throwable) -> Result<(), Throwable> {
        if self == other {
            return Err(
                Throwable::from_cause("java.lang.IllegalArgumentException", other.clone())
                    .with_message("Self-suppression not permitted"),
            );
        }
        self.0.suppressed.borrow_mut().push(other.clone());
        Ok(())
    }

    fn with_message(self, message: &str) -> Throwable {
        let cause = self.0.cause.clone();
        Throwable::build(self.0.classes.clone(), Some(message.into()), cause)
    }

    /// `e.getSuppressed()`.
    pub fn get_suppressed(&self) -> Array<Throwable> {
        self.0.suppressed.borrow().clone().into()
    }

    /// `e.toString()`: `class: message`, or the class alone.
    pub fn to_jstring(&self) -> JString {
        let class = JString::new(self.class_name());
        match &self.0.message {
            Some(message) => class.concat(": ").concat(message),
            None => class,
        }
    }

    /// What `e.printStackTrace()` writes, without the lines of the stack
    /// (`\tat Main.run(Main.java:7)`, `\t... 3 more`), which a converted
    /// program has not: the exception, what it suppressed, and its causes.
    pub fn stack_trace_text(&self) -> JString {
        let mut text = JString::default();
        self.describe("", "", &mut Vec::new(), &mut text);
        text
    }

    fn describe(&self, indent: &str, caption: &str, seen: &mut Vec<Throwable>, text: &mut JString) {
        let start = text.concat(indent).concat(caption);
        if seen.contains(self) {
            *text = start
                .concat("[CIRCULAR REFERENCE: ")
                .concat(self.to_jstring())
                .concat("]\n");
            return;
        }
        *text = start.concat(self.to_jstring()).concat("\n");
        seen.push(self.clone());
        let deeper = format!("{indent}\t");
        for other in self.0.suppressed.borrow().iter() {
            other.describe(&deeper, "Suppressed: ", seen, text);
        }
        if let Some(cause) = &self.0.cause {
            cause.describe(indent, "Caused by: ", seen, text);
        }
    }
}

/// What the type of an exception class of the program holds: a
/// [`Throwable`] that is of that class. Only `with_super` and `catch` of the
/// class make one. A `Throwable` of the JDK's class in its place would be
/// caught by no `catch` for the program's.
// Without a `From` for `Throwable`: with a second one Rust cannot tell what
// error a closure with a `?` gives.
#[derive(Clone)]
pub struct Declared(Throwable);

impl Throwable {
    /// The exception as one of `class`, if it is one or of a class below it.
    pub fn as_class(&self, class: &str) -> Option<Declared> {
        self.is_instance(class).then(|| Declared(self.clone()))
    }
}

impl AsRef<Throwable> for Declared {
    fn as_ref(&self) -> &Throwable {
        &self.0
    }
}

impl Object for Throwable {
    fn class_name(&self) -> &str {
        self.class_name()
    }

    fn equals(&self, other: &Throwable) -> bool {
        self.same(other)
    }

    fn same(&self, other: &Throwable) -> bool {
        self.same(other)
    }

    fn hash_code(&self) -> i32 {
        hash::identity(&self.0)
    }

    fn to_jstring(&self) -> JString {
        self.to_jstring()
    }
}

/// `==` on two references.
impl PartialEq for Throwable {
    fn eq(&self, other: &Throwable) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Throwable {}

impl std::error::Error for Throwable {}

impl fmt::Display for Throwable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_jstring().fmt(f)
    }
}

impl fmt::Debug for Throwable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
