//! `java.io.File`.

use std::fs;

use super::exceptions::system_text;
use super::{JString, Object, OrThrow, Path, Throwable, disk};

/// A Java `File`: a path, whether there is a file or not. It never changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File(JString);

/// What names a file: a string, or a [`File`].
pub trait FileName {
    /// The file with this name.
    fn file(&self) -> File;
}

impl FileName for File {
    fn file(&self) -> File {
        self.clone()
    }
}

impl FileName for str {
    fn file(&self) -> File {
        File::new(self)
    }
}

impl FileName for String {
    fn file(&self) -> File {
        File::new(self)
    }
}

impl FileName for JString {
    fn file(&self) -> File {
        File::new(self)
    }
}

impl<T: FileName + ?Sized> FileName for &T {
    fn file(&self) -> File {
        (**self).file()
    }
}

const SLASH: u16 = b'/' as u16;

/// The path with one `/` where there are more, and none at the end.
fn normal(path: &JString) -> JString {
    let units = path.units();
    let double = units.windows(2).any(|pair| pair == [SLASH, SLASH]);
    if !double && (units.len() == 1 || units.last() != Some(&SLASH)) {
        return path.clone();
    }
    let mut kept: Vec<u16> = Vec::new();
    for unit in units.iter() {
        if *unit != SLASH || kept.last() != Some(&SLASH) {
            kept.push(*unit);
        }
    }
    if kept.len() > 1 && kept.last() == Some(&SLASH) {
        kept.pop();
    }
    JString::from_units(&kept)
}

impl File {
    /// `File.separator`.
    pub const SEPARATOR: &'static str = "/";

    /// `new File(path)`.
    pub fn new(path: impl Into<JString>) -> File {
        File(normal(&path.into()))
    }

    /// `new File(parent, child)`, where the parent is a string or a `File`.
    pub fn within(parent: impl FileName, child: impl Into<JString>) -> File {
        let (parent, child) = (parent.file().0, normal(&child.into()));
        // Below the empty path stands what is below the root.
        let root = parent.is_empty() || parent == File::SEPARATOR;
        File(if child == File::SEPARATOR || child.is_empty() {
            match root {
                true => File::SEPARATOR.into(),
                false => parent,
            }
        } else {
            let start = if root { "".into() } else { parent };
            match child.starts_with(File::SEPARATOR) {
                true => start.concat(child),
                false => start.concat(File::SEPARATOR).concat(child),
            }
        })
    }

    fn last_slash(&self) -> i32 {
        self.0.last_index_of(File::SEPARATOR)
    }

    /// `f.getName()`: what stands behind the last `/`.
    pub fn get_name(&self) -> JString {
        self.0.substring_from(self.last_slash() + 1).or_throw()
    }

    /// `f.getPath()`, `f.toString()`.
    pub fn get_path(&self) -> JString {
        self.0.clone()
    }

    /// `f.getParent()`: what stands before the name, `None` for one name
    /// and for `/`.
    pub fn get_parent(&self) -> Option<JString> {
        match self.last_slash() {
            -1 => None,
            0 => (self.0.length() > 1).then(|| File::SEPARATOR.into()),
            n => Some(self.0.substring(0, n).or_throw()),
        }
    }

    /// `f.toPath()`: `InvalidPathException`, thrown, for a name that no file
    /// can have.
    pub fn to_path(&self) -> Path {
        Path::of(self.0.clone(), &[]).or_throw()
    }

    /// `f.exists()`.
    pub fn exists(&self) -> bool {
        disk::stat(&self.0).is_ok()
    }

    /// `f.isFile()`.
    pub fn is_file(&self) -> bool {
        disk::stat(&self.0).is_ok_and(|what| what.is_file())
    }

    /// `f.isDirectory()`.
    pub fn is_directory(&self) -> bool {
        disk::stat(&self.0).is_ok_and(|what| what.is_dir())
    }

    /// `f.length()`: how many bytes it has, 0 when there is no such file.
    pub fn file_length(&self) -> i64 {
        disk::stat(&self.0).map_or(0, |what| what.len() as i64)
    }

    /// `f.createNewFile()`: `false` when there is one already.
    pub fn create_new_file(&self) -> Result<bool, Throwable> {
        let failed = |reason: &str| Err(Throwable::new("java.io.IOException", reason));
        let Some(place) = disk::place(&self.0) else {
            return failed("Invalid file path");
        };
        let mut new = fs::OpenOptions::new();
        match disk::open(&place, new.write(true).create_new(true), true)? {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => failed(&system_text(&e)),
        }
    }

    /// `f.mkdir()`: whether it made the folder.
    pub fn mkdir(&self) -> bool {
        disk::place(&self.0).is_some_and(|place| disk::make_folder(&place).or_throw().is_ok())
    }

    /// `f.mkdirs()`: whether it made the folder, and those above it that
    /// were not there.
    pub fn mkdirs(&self) -> bool {
        !self.exists() && (self.mkdir() || self.make_with_parents().is_some())
    }

    fn make_with_parents(&self) -> Option<()> {
        let whole = disk::canonical(&disk::place(&self.0)?).ok()?;
        disk::make_folders(whole.parent()?).or_throw().ok()?;
        disk::make_folder(&whole).or_throw().ok()
    }
}

impl Object for File {
    const PLAIN: bool = true;

    fn class_name(&self) -> &str {
        "java.io.File"
    }

    fn equals(&self, other: &File) -> bool {
        self == other
    }

    fn hash_code(&self) -> i32 {
        self.0.hash_code() ^ 1_234_321
    }

    fn to_jstring(&self) -> JString {
        self.get_path()
    }

    fn compare_to(&self, other: &File) -> Option<i32> {
        Some(self.0.compare_to(&other.0))
    }
}
