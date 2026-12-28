//! The files and folders of the system: what `java.io` and `java.nio.file`
//! are built on. A new file has the permission bits 0666 and a new folder
//! 0777, without those of the umask, as in the JDK.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use super::exceptions::system_text;
use super::{JString, Throwable};

/// The name of a file as the system has it, with `?` for an unpaired
/// surrogate. No file has a name with a NUL.
pub(super) fn place(name: &JString) -> Option<PathBuf> {
    let name = name.to_string();
    (!name.contains('\0')).then(|| name.into())
}

/// What the system knows of the file `name`; the empty name is the current
/// folder.
pub(super) fn stat(name: &JString) -> io::Result<fs::Metadata> {
    let place = place(name).ok_or(ErrorKind::NotFound)?;
    fs::metadata(match name.is_empty() {
        true => Path::new("."),
        false => &place,
    })
}

/// Opens a file for a stream of `java.io`: `FileNotFoundException` with the
/// reason of the system.
pub(super) fn open_stream(name: &JString, options: &OpenOptions) -> Result<fs::File, Throwable> {
    let class = "java.io.FileNotFoundException";
    let Some(place) = place(name) else {
        return Err(Throwable::new(class, "Invalid file path"));
    };
    let failed = |reason: &str| {
        let message = name.concat(" (").concat(reason).concat(")");
        Throwable::new(class, message)
    };
    let file = options.open(place).map_err(|e| failed(&system_text(&e)))?;
    // A folder can be opened to read.
    match file.metadata() {
        Ok(what) if what.is_dir() => Err(failed("Is a directory")),
        _ => Ok(file),
    }
}

/// How `FileOutputStream` and `FileWriter` open a file.
pub(super) fn to_write(append: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    match append {
        true => options.append(true),
        false => options.truncate(true),
    };
    options
}

/// The path from the root on without links, `.` and `..`, also where there
/// is no file yet.
pub(super) fn canonical(place: &Path) -> io::Result<PathBuf> {
    let whole = std::env::current_dir()?.join(place);
    let mut start = whole.as_path();
    let mut path = loop {
        match (fs::canonicalize(start), start.parent()) {
            (Ok(path), _) => break path,
            (Err(_), Some(parent)) => start = parent,
            (Err(e), None) => return Err(e),
        }
    };
    let rest = whole.strip_prefix(start).unwrap_or(Path::new(""));
    for part in rest.components() {
        match part {
            Component::Normal(name) => path.push(name),
            Component::ParentDir => _ = path.pop(),
            _ => {}
        }
    }
    Ok(path)
}
