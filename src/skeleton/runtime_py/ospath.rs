//! Python's `os.path` and `os.getcwd` on POSIX, for a program that calls
//! one (issue #256). Unlike `py::Path`, which reads a path as `pathlib`
//! does (`a//b/` is `a/b`, the empty path is `.`), they use the path as
//! written. All of them only read.

/// `os.path.exists(path)`: false for a broken link, the empty path and a
/// path the system does not let the program look at.
pub fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

/// `os.path.isfile(path)`: a regular file, or a link to one.
pub fn is_file(path: &str) -> bool {
    std::path::Path::new(path).is_file()
}

/// `os.path.isdir(path)`: a folder, or a link to one.
pub fn is_dir(path: &str) -> bool {
    std::path::Path::new(path).is_dir()
}

/// `os.path.join(path, *parts)`: a part that starts with `/` drops what is
/// before it, an empty last part leaves a `/` at the end.
pub fn join(path: &str, parts: &[&str]) -> String {
    let mut out = path.to_string();
    for part in parts {
        if part.starts_with('/') || out.is_empty() {
            out.clear();
        } else if !out.ends_with('/') {
            out.push('/');
        }
        out.push_str(part);
    }
    out
}

/// `os.path.split(path)`: what is before and after the last `/`
/// (`("a", "")` for `a/`).
pub fn split(path: &str) -> (String, String) {
    let (head, tail) = path.split_at(path.rfind('/').map_or(0, |i| i + 1));
    let trimmed = head.trim_end_matches('/');
    let head = if trimmed.is_empty() { head } else { trimmed };
    (head.to_string(), tail.to_string())
}

/// `os.path.dirname(path)`: the first half of `split` (empty for `a`).
pub fn dirname(path: &str) -> String {
    split(path).0
}

/// `os.path.basename(path)`: the second half of `split` (empty for `a/`).
pub fn basename(path: &str) -> String {
    split(path).1
}

/// `os.path.splitext(path)`: `("a.tar", ".gz")` for `a.tar.gz`; dots a
/// name starts with begin no extension (`(".bashrc", "")`).
pub fn splitext(path: &str) -> (String, String) {
    let name = path.rfind('/').map_or(0, |i| i + 1);
    let dots = path[name..].len() - path[name..].trim_start_matches('.').len();
    let at = match path[name + dots..].rfind('.') {
        Some(i) => name + dots + i,
        None => path.len(),
    };
    (path[..at].to_string(), path[at..].to_string())
}

/// `os.path.normpath(path)`: without `//`, `.` and the names `..` takes
/// back; `.` for the empty path. Two `/` at the start stay two.
pub fn normpath(path: &str) -> String {
    let root = match path.len() - path.trim_start_matches('/').len() {
        0 => "",
        2 => "//",
        _ => "/",
    };
    let mut names: Vec<&str> = Vec::new();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." if names.last().is_some_and(|last| *last != "..") => {
                names.pop();
            }
            ".." if !root.is_empty() => {}
            _ => names.push(name),
        }
    }
    let text = format!("{root}{}", names.join("/"));
    if text.is_empty() { ".".into() } else { text }
}

/// What depends on where the program runs, not on the path alone.
pub mod env {
    use super::super::PyErr;

    /// `os.getcwd()`.
    pub fn getcwd() -> String {
        text_of(std::env::current_dir())
    }

    /// Python gives a name that is not UTF-8 with surrogates, which no
    /// `String` holds, and an error for a folder that is gone.
    pub(crate) fn text_of(dir: std::io::Result<std::path::PathBuf>) -> String {
        match dir.map(|dir| dir.into_os_string().into_string()) {
            Ok(Ok(dir)) => dir,
            Ok(Err(_)) => panic!("a folder name that is not UTF-8 is outside rustport v1"),
            Err(_) => panic!("a working folder that is gone is outside rustport v1"),
        }
    }

    /// `os.path.abspath(path)`: from the working folder, normalized; links
    /// are not followed.
    pub fn abspath(path: &str) -> String {
        if path.starts_with('/') {
            super::normpath(path)
        } else {
            super::normpath(&super::join(&getcwd(), &[path]))
        }
    }

    /// `os.path.getsize(path)` in bytes; the `OSError` is Python's
    /// (`FileNotFoundError: [Errno 2] No such file or directory: 'x'`).
    pub fn getsize(path: &str) -> Result<i64, PyErr> {
        if path.contains('\0') {
            return Err(PyErr::value_error("stat: embedded null character in path"));
        }
        match std::fs::metadata(path) {
            Ok(found) => Ok(found.len() as i64),
            Err(e) => Err(PyErr::os_error(&e, path)),
        }
    }
}
