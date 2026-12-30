//! The files and folders of the system: what `java.io` and `java.nio.file`
//! are built on. A new file has the permission bits 0666 and a new folder
//! 0777, without those of the umask, as in the JDK.
//!
//! Every file and folder is made here, by [`rt_open`], [`rt_mkdir`] and
//! [`rt_mkdirs`], which first look at what the original may do. They are
//! public by the rule for `rt_` names alone: this module is not.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use super::StandardOpenOption::{self, *};
use super::exceptions::{illegal_argument, system_text};
use super::{JString, Throwable, files};

// Issue #71: the most permission bits the program may give a file and a
// folder it makes, from the original's calls (`None`: no cap). `src/main.rs`
// seals them before anything else runs; a later call changes nothing. Until
// then no file and no folder can be made. That is all it says: an option
// such as `APPEND` or `TRUNCATE_EXISTING` alone makes no file, so it writes
// or empties one that is there already, whatever the caps are and also
// before they are sealed. Not public: the prompt shows the public items
// only.
pub(crate) fn seal_mode_caps(file: Option<u32>, folder: Option<u32>) {
    let _ = MODE_CAPS.set(Some(ModeCaps { file, folder }));
}

struct ModeCaps {
    file: Option<u32>,
    folder: Option<u32>,
}

/// `None` when something was to be made before they were sealed.
static MODE_CAPS: OnceLock<Option<ModeCaps>> = OnceLock::new();

/// Refuses to make a file or a folder with permission bits past the cap,
/// right before the system call. `SecurityException` is what the JDK has for
/// a file that the program may not make; `mkdir`, which has no other way to
/// tell, throws it too.
fn check_mode(place: &Path, bits: u32, cap: fn(&ModeCaps) -> Option<u32>) -> Result<(), Throwable> {
    let why = match MODE_CAPS.get_or_init(|| None).as_ref().map(cap) {
        None => "the permission bits the original program gives are not known".to_string(),
        Some(Some(cap)) if bits & !cap != 0 => format!(
            "permission bits {bits:04o} are more than the original program gives ({cap:04o})"
        ),
        Some(_) => return Ok(()),
    };
    let message = format!("{}: {why}", place.display());
    Err(Throwable::new("java.lang.SecurityException", message))
}

/// Opens a file to write; with `makes`, the options make one.
pub fn rt_open(
    place: &Path,
    options: &OpenOptions,
    makes: bool,
) -> Result<io::Result<fs::File>, Throwable> {
    if makes {
        check_mode(place, 0o666, |caps| caps.file)?;
    }
    Ok(options.open(place))
}

pub fn rt_mkdir(place: &Path) -> Result<io::Result<()>, Throwable> {
    check_mode(place, 0o777, |caps| caps.folder)?;
    Ok(fs::create_dir(place))
}

/// Makes the folder and those above it that are not there.
pub fn rt_mkdirs(place: &Path) -> Result<io::Result<()>, Throwable> {
    check_mode(place, 0o777, |caps| caps.folder)?;
    Ok(fs::create_dir_all(place))
}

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

/// Opens a file to read it with a stream of `java.io`.
pub(super) fn open_to_read(name: &JString) -> Result<fs::File, Throwable> {
    let file = fs::File::open(stream_place(name)?);
    stream_of(name, file)
}

/// Opens a file to write it with a stream of `java.io`, which makes it.
pub fn rt_open_with(name: &JString, append: bool) -> Result<fs::File, Throwable> {
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    match append {
        true => options.append(true),
        false => options.truncate(true),
    };
    let file = rt_open(&stream_place(name)?, &options, true)?;
    stream_of(name, file)
}

/// Opens a file to write it with a function of `Files`, as the options say:
/// `IllegalArgumentException` for two that do not go together.
pub fn rt_open_path(
    path: &super::Path,
    options: &[StandardOpenOption],
) -> Result<fs::File, Throwable> {
    let options = match options {
        [] => &[Create, TruncateExisting],
        some => some,
    };
    let has = |option| options.contains(&option);
    if has(Read) {
        return Err(illegal_argument("READ not allowed"));
    }
    if has(Append) && has(TruncateExisting) {
        let message = "APPEND + TRUNCATE_EXISTING not allowed";
        return Err(illegal_argument(message));
    }
    let mut open = OpenOptions::new();
    open.write(true)
        .append(has(Append))
        .truncate(has(TruncateExisting))
        .create(has(Create))
        .create_new(has(CreateNew));
    let place = files::place(path);
    let file = rt_open(place.as_ref(), &open, has(Create) || has(CreateNew))?;
    file.map_err(|e| files::failed(path, &e))
}

const NOT_FOUND: &str = "java.io.FileNotFoundException";

fn stream_place(name: &JString) -> Result<PathBuf, Throwable> {
    place(name).ok_or_else(|| Throwable::new(NOT_FOUND, "Invalid file path"))
}

/// The file `name`, which is open for a stream of `java.io`, or
/// `FileNotFoundException` with the reason of the system.
fn stream_of(name: &JString, file: io::Result<fs::File>) -> Result<fs::File, Throwable> {
    let failed = |reason: &str| {
        let message = name.concat(" (").concat(reason).concat(")");
        Throwable::new(NOT_FOUND, message)
    };
    let file = file.map_err(|e| failed(&system_text(&e)))?;
    // A folder can be opened to read.
    match file.metadata() {
        Ok(what) if what.is_dir() => Err(failed("Is a directory")),
        _ => Ok(file),
    }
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
