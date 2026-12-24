//! Python's `os.mkdir` and `os.makedirs`, for a program that calls one
//! (issue #182). Unlike `py::Path::rt_mkdir`, which reads its path as
//! `pathlib` does (`a//b/` is `a/b`), they use the path as written, also in
//! the text of an error. (`rt_`: they change files, see
//! `TextIO::rt_open_write`.)

use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

use super::{PyErr, check_folder_mode};

/// `os.mkdir(path, mode)`: `mode` is `None` when the call gives none
/// (0o777); the umask applies. A `py::Path` is given as `&py::str(&p)`.
pub fn rt_mkdir(path: &str, mode: Option<u32>) -> Result<(), PyErr> {
    if path.contains('\0') {
        panic!("a path with a NUL character is outside rustport v1");
    }
    let mode = mode.unwrap_or(0o777);
    check_folder_mode(path, mode)?;
    std::fs::DirBuilder::new()
        .mode(mode)
        .create(path)
        .map_err(|e| PyErr::os_error(&e, path))
}

/// `os.makedirs(path, mode, exist_ok)`: missing parents are made first,
/// with 0o777; `mode` is for the last folder. With `exist_ok` a folder that
/// exists is fine, a file is not. An error names the folder that could not
/// be made, as Python's does.
pub fn rt_makedirs(path: &str, exist_ok: bool, mode: Option<u32>) -> Result<(), PyErr> {
    let (mut head, mut tail) = split(path);
    if tail.is_empty() {
        (head, tail) = split(head);
    }
    if !head.is_empty() && !tail.is_empty() && !Path::new(head).exists() {
        match rt_makedirs(head, exist_ok, None) {
            Err(e) if !e.is("FileExistsError") => return Err(e),
            _ => {}
        }
        // `new/.` exists once `new` does.
        if tail == "." {
            return Ok(());
        }
    }
    match rt_mkdir(path, mode) {
        Err(e) if !exist_ok || !Path::new(path).is_dir() => Err(e),
        _ => Ok(()),
    }
}

// `os.path.split` of a POSIX path.
fn split(path: &str) -> (&str, &str) {
    let (head, tail) = path.split_at(path.rfind('/').map_or(0, |i| i + 1));
    let trimmed = head.trim_end_matches('/');
    (if trimmed.is_empty() { head } else { trimmed }, tail)
}
