//! `java.nio.file.Path`.

use std::cell::RefCell;
use std::rc::Rc;
use std::vec;

use super::exceptions::{illegal_argument, no_such_element};
use super::iterator::Elements;
use super::{File, Iterate, Iterator, JString, Object, Throwable};

/// A Java `Path`: names with `/` between them, whether there is a file or
/// not. It never changes. `for (Path name : p)` is `for name in &p`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path(Rc<str>);

fn invalid(reason: &str, path: &JString) -> Throwable {
    let message = JString::from(reason).concat(": ").concat(path);
    Throwable::new("java.nio.file.InvalidPathException", message)
}

impl Path {
    /// `Path.of(first, more...)`, `Paths.get(first, more...)`: `Path::of("a",
    /// &["b.txt".into()])?` is `a/b.txt`. `InvalidPathException` for a name
    /// that no file can have.
    pub fn of(first: impl Into<JString>, more: &[JString]) -> Result<Path, Throwable> {
        let mut path = first.into();
        for part in more.iter().filter(|part| !part.is_empty()) {
            let before = if path.is_empty() { "" } else { "/" };
            path = path.concat(before).concat(part);
        }
        if path.contains("\0") {
            return Err(invalid("Nul character not allowed", &path));
        }
        // Without the slashes that say nothing.
        let path = File::new(path).get_path();
        match String::from_utf16(&path.units()) {
            Ok(path) => Ok(Path(path.into())),
            Err(_) => Err(invalid(
                "Malformed input or input contains unmappable characters",
                &path,
            )),
        }
    }

    /// The path of these names.
    fn made(absolute: bool, names: &[&str]) -> Path {
        let start = if absolute { "/" } else { "" };
        Path([start, &names.join("/")].concat().into())
    }

    /// The names; the empty path has one, `/` has none.
    fn names(&self) -> Vec<&str> {
        match self.0.strip_prefix('/').unwrap_or(&self.0) {
            "" if self.is_absolute() => Vec::new(),
            names => names.split('/').collect(),
        }
    }

    /// `p.isAbsolute()`: whether it begins with `/`.
    pub fn is_absolute(&self) -> bool {
        self.0.starts_with('/')
    }

    /// `p.resolve(other)` for a string: `p/other`, or `other` alone when
    /// that is absolute. `InvalidPathException` as in [`of`](Path::of).
    pub fn resolve(&self, other: impl Into<JString>) -> Result<Path, Throwable> {
        Ok(self.resolve_path(&Path::of(other, &[])?))
    }

    /// `p.resolve(other)` for a `Path`.
    pub fn resolve_path(&self, other: &Path) -> Path {
        if other.is_absolute() || self.0.is_empty() {
            other.clone()
        } else if other.0.is_empty() {
            self.clone()
        } else {
            let names = [self.names(), other.names()].concat();
            Path::made(self.is_absolute(), &names)
        }
    }

    /// `p.getFileName()`: the last name, `None` for `/`.
    pub fn get_file_name(&self) -> Option<Path> {
        let last = self.names().pop()?;
        Some(Path::made(false, &[last]))
    }

    /// `p.getParent()`: the path without the last name, `None` when nothing
    /// is left.
    pub fn get_parent(&self) -> Option<Path> {
        let mut names = self.names();
        names.pop()?;
        let left = self.is_absolute() || !names.is_empty();
        left.then(|| Path::made(self.is_absolute(), &names))
    }

    /// `p.getNameCount()`.
    pub fn get_name_count(&self) -> i32 {
        self.names().len() as i32
    }

    /// `p.getName(index)`: `IllegalArgumentException` when there is none.
    pub fn get_name(&self, index: i32) -> Result<Path, Throwable> {
        match self.names().get(index as usize) {
            Some(name) if index >= 0 => Ok(Path::made(false, &[name])),
            _ => Err(illegal_argument(None::<JString>)),
        }
    }

    /// `p.iterator()`: the names, each as a path; the empty path has one,
    /// which is empty, and `/` has none.
    pub fn iterator(&self) -> Iterator<Path> {
        let names = self.names().into_iter();
        let names: Vec<Path> = names.map(|name| Path::made(false, &[name])).collect();
        Iterator::new(Names(RefCell::new(names.into_iter())))
    }

    /// `p.forEach(action)`.
    pub fn for_each(
        &self,
        action: impl FnMut(Path) -> Result<(), Throwable>,
    ) -> Result<(), Throwable> {
        self.into_iter().try_for_each(action)
    }

    /// The names without `.` and, where a name stands before it, `..`.
    fn normal_names(&self) -> Vec<&str> {
        let mut kept: Vec<&str> = Vec::new();
        for name in self.names() {
            match (name, kept.last()) {
                ("" | ".", _) => {}
                ("..", Some(before)) if *before != ".." => _ = kept.pop(),
                ("..", None) if self.is_absolute() => {}
                _ => kept.push(name),
            }
        }
        kept
    }

    /// `p.normalize()`: without `.` and without `a/..`.
    pub fn normalize(&self) -> Path {
        Path::made(self.is_absolute(), &self.normal_names())
    }

    /// `p.relativize(other)`: the way from here to `other`, such as
    /// `../b.txt`. `IllegalArgumentException` when there is none.
    pub fn relativize(&self, other: &Path) -> Result<Path, Throwable> {
        if self.is_absolute() != other.is_absolute() {
            return Err(illegal_argument("'other' is different type of Path"));
        }
        if self.0.is_empty() {
            return Ok(other.clone());
        }
        let (from, to) = (self.normal_names(), other.normal_names());
        let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
        let (from, to) = (&from[same..], &to[same..]);
        if from.contains(&"..") {
            let (from, to) = (&self.0, &other.0);
            return Err(illegal_argument(format!(
                "Unable to compute relative  path from {from} to {to}"
            )));
        }
        let up = vec![".."; from.len()];
        Ok(Path::made(false, &[&up, to].concat()))
    }

    /// `p.startsWith(other)` for a string, which goes name by name.
    pub fn starts_with(&self, other: impl Into<JString>) -> Result<bool, Throwable> {
        Ok(self.starts_with_path(&Path::of(other, &[])?))
    }

    /// `p.startsWith(other)` for a `Path`.
    pub fn starts_with_path(&self, other: &Path) -> bool {
        self.is_absolute() == other.is_absolute() && self.names().starts_with(&other.names())
    }

    /// `p.endsWith(other)` for a string, which goes name by name.
    pub fn ends_with(&self, other: impl Into<JString>) -> Result<bool, Throwable> {
        Ok(self.ends_with_path(&Path::of(other, &[])?))
    }

    /// `p.endsWith(other)` for a `Path`.
    pub fn ends_with_path(&self, other: &Path) -> bool {
        match other.is_absolute() {
            true => self == other,
            false => self.names().ends_with(&other.names()),
        }
    }

    /// `p.toFile()`.
    pub fn to_file(&self) -> File {
        File::new(&*self.0)
    }
}

/// The names that are left.
struct Names(RefCell<vec::IntoIter<Path>>);

impl Iterate<Path> for Names {
    fn has_next(&self) -> bool {
        !self.0.borrow().as_slice().is_empty()
    }

    fn next(&self) -> Result<Path, Throwable> {
        self.0.borrow_mut().next().ok_or_else(no_such_element)
    }
}

impl IntoIterator for &Path {
    type Item = Path;
    type IntoIter = Elements<Path>;

    fn into_iter(self) -> Elements<Path> {
        self.iterator().into_iter()
    }
}

impl IntoIterator for Path {
    type Item = Path;
    type IntoIter = Elements<Path>;

    fn into_iter(self) -> Elements<Path> {
        self.iterator().into_iter()
    }
}

impl Object for Path {
    const PLAIN: bool = true;

    fn class_name(&self) -> &str {
        "sun.nio.fs.UnixPath"
    }

    fn equals(&self, other: &Path) -> bool {
        self == other
    }

    fn hash_code(&self) -> i32 {
        let bytes = self.0.bytes();
        bytes.fold(0, |h: i32, b| h.wrapping_mul(31).wrapping_add(b.into()))
    }

    fn to_jstring(&self) -> JString {
        (&*self.0).into()
    }

    /// Byte by byte.
    fn compare_to(&self, other: &Path) -> Option<i32> {
        let mut pairs = self.0.bytes().zip(other.0.bytes());
        let different = pairs.find(|(a, b)| a != b);
        Some(match different {
            Some((a, b)) => i32::from(a) - i32::from(b),
            None => self.0.len() as i32 - other.0.len() as i32,
        })
    }
}
