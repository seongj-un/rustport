//! File reading with size caps, and folder walks that never follow links.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::text::escape_controls;

/// Largest `sample.toml`/`case.toml` read (1 MiB).
pub const MAX_TOML_BYTES: u64 = 1024 * 1024;

/// Limits for one walk over a folder tree.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Files and folders together.
    pub max_entries: usize,
    /// Sum of file sizes.
    pub max_bytes: u64,
}

/// Limits for inputs, work folders, expected files and crate copies:
/// 10,000 entries and 64 MiB in total.
pub const TREE_LIMITS: Limits = Limits {
    max_entries: 10_000,
    max_bytes: 64 * 1024 * 1024,
};

/// Why a folder walk stopped.
#[derive(Debug)]
pub enum WalkError {
    Link(String),
    Special(String),
    BadName(String),
    TooManyEntries(usize),
    TooLarge(u64),
    Io(String, io::Error),
}

impl fmt::Display for WalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WalkError::Link(path) => {
                write!(f, "링크는 다루지 않습니다: {}", escape_controls(path))
            }
            WalkError::Special(path) => write!(
                f,
                "일반 파일이나 폴더가 아닌 항목이 있습니다: {}",
                escape_controls(path)
            ),
            WalkError::BadName(path) => {
                write!(f, "UTF-8이 아니거나 제어 문자가 든 이름입니다: {path}")
            }
            WalkError::TooManyEntries(max) => {
                write!(f, "파일과 폴더가 너무 많습니다(최대 {max}개)")
            }
            WalkError::TooLarge(max) => {
                write!(f, "파일 크기 합계가 너무 큽니다(최대 {max}바이트)")
            }
            WalkError::Io(path, err) => write!(f, "{}: {err}", escape_controls(path)),
        }
    }
}

impl std::error::Error for WalkError {}

/// Reads a whole file, failing with `ErrorKind::FileTooLarge` past `cap` bytes.
pub fn read_capped(path: &Path, cap: u64) -> io::Result<Vec<u8>> {
    read_capped_from(File::open(path)?, cap)
}

fn read_capped_from(file: File, cap: u64) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    file.take(cap.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > cap {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("larger than {cap} bytes"),
        ));
    }
    Ok(buf)
}

/// Opens the regular file `root/rel` (`rel` `/`-separated) for reading
/// without following a link anywhere below `root`. The walk goes folder by
/// folder through descriptors opened with `O_NOFOLLOW`, so swapping a
/// folder for a link between a check and the open changes nothing. The
/// folders are opened with `O_PATH`: as with a plain path, passing through
/// one needs search permission only, not read permission. A link
/// is `ErrorKind::InvalidInput` (`link: ...`), as is anything at the end
/// that is not a regular file (a folder, a FIFO, a device).
pub fn open_below(root: &Path, rel: &str) -> io::Result<File> {
    let (dir, last, path) = walk_below(root, rel)?;
    // Non-blocking: opening a FIFO must not wait for a writer.
    let file = open_at(
        Some(&dir),
        last.as_bytes(),
        libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK,
    )
    .map_err(|e| refused(e, &path, false))?;
    if !file.metadata()?.is_file() {
        return Err(invalid("not a regular file", &path));
    }
    Ok(file)
}

fn invalid(what: &str, path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{what}: {}", path.display()),
    )
}

/// What an open refused: a link, or (for a folder on the way) something
/// that is not a folder. Asked only to word the error.
fn refused(e: io::Error, path: &Path, folder: bool) -> io::Error {
    if !matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) {
        return e;
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => invalid("link", path),
        Ok(_) if folder => invalid("not a folder", path),
        _ => e,
    }
}

/// The walk of [`open_below`] up to the folder that holds the last part of
/// `rel`: that folder (an `O_PATH` descriptor), the last part, and the
/// whole path for messages.
fn walk_below<'a>(root: &Path, rel: &'a str) -> io::Result<(File, &'a str, PathBuf)> {
    use std::os::unix::ffi::OsStrExt;
    let parts: Vec<&str> = rel.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not a plain relative path: {rel}"),
        ));
    }
    let mut path = root.to_path_buf();
    // `root` itself is the caller's and may be reached through links.
    let folder = libc::O_PATH | libc::O_DIRECTORY;
    let mut dir = open_at(None, root.as_os_str().as_bytes(), folder)?;
    let (last, folders) = parts.split_last().expect("split gives one part at least");
    for part in folders {
        path.push(part);
        dir = open_at(Some(&dir), part.as_bytes(), folder | libc::O_NOFOLLOW)
            .map_err(|e| refused(e, &path, true))?;
    }
    path.push(last);
    Ok((dir, last, path))
}

/// `openat(dir, name, flags | O_CLOEXEC)`; without `dir`, `name` is a path
/// from the current folder (or an absolute one).
fn open_at(dir: Option<&File>, name: &[u8], flags: libc::c_int) -> io::Result<File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let name = std::ffi::CString::new(name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in a path"))?;
    // SAFETY: `dir`, when given, is an open descriptor and `name` a
    // NUL-terminated string, both alive for the call; no other memory is
    // passed.
    let fd = unsafe {
        libc::openat(
            dir.map_or(libc::AT_FDCWD, |dir| dir.as_raw_fd()),
            name.as_ptr(),
            flags | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `openat` returned a new descriptor that nothing else owns.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Removes the file `root/rel` (`rel` `/`-separated) without following a
/// link anywhere below `root`: the folders on the way are walked as in
/// [`open_below`] (a link there is `ErrorKind::InvalidInput`), and a link at
/// the end is removed itself, not what it points at. `Ok(false)`: nothing
/// was there (the file, or a folder on the way).
pub fn remove_file_below(root: &Path, rel: &str) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    let (dir, last, _) = match walk_below(root, rel) {
        Ok(found) => found,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let name = std::ffi::CString::new(last)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in a path"))?;
    // SAFETY: `dir` is an open descriptor and `name` a NUL-terminated
    // string, both alive for the call; no other memory is passed.
    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } == 0 {
        return Ok(true);
    }
    match io::Error::last_os_error() {
        e if e.kind() == io::ErrorKind::NotFound => Ok(false),
        e => Err(e),
    }
}

/// Like [`read_capped`] for `root/rel` (`rel` `/`-separated), without
/// following a link anywhere below `root` ([`open_below`]). A link is
/// `ErrorKind::InvalidInput`.
pub fn read_capped_below(root: &Path, rel: &str, cap: u64) -> io::Result<Vec<u8>> {
    read_capped_from(open_below(root, rel)?, cap)
}

/// Regular files under `root` as `/`-separated relative paths with their full
/// paths, sorted by relative path. Links, sockets and other special files are
/// errors, as are names that are not UTF-8 or hold control characters.
/// Folders named in `skip_top` directly under `root` are left out.
pub fn list_files(
    root: &Path,
    limits: Limits,
    skip_top: &[&str],
) -> Result<Vec<(String, PathBuf)>, WalkError> {
    let mut files = Vec::new();
    let mut entries_seen = 0usize;
    let mut stack = vec![(String::new(), root.to_path_buf())];
    while let Some((prefix, dir)) = stack.pop() {
        let shown = if prefix.is_empty() { "." } else { &prefix };
        let entries = fs::read_dir(&dir).map_err(|e| WalkError::Io(shown.to_string(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| WalkError::Io(shown.to_string(), e))?;
            entries_seen += 1;
            if entries_seen > limits.max_entries {
                return Err(WalkError::TooManyEntries(limits.max_entries));
            }
            let raw_name = entry.file_name();
            let rel_of = |name: &str| {
                if prefix.is_empty() {
                    name.to_string()
                } else {
                    format!("{prefix}/{name}")
                }
            };
            let name = match raw_name.to_str() {
                Some(name) if !name.chars().any(char::is_control) => name.to_string(),
                _ => {
                    return Err(WalkError::BadName(escape_controls(&rel_of(
                        &raw_name.to_string_lossy(),
                    ))));
                }
            };
            let rel = rel_of(&name);
            let file_type = entry
                .file_type()
                .map_err(|e| WalkError::Io(rel.clone(), e))?;
            if file_type.is_symlink() {
                return Err(WalkError::Link(rel));
            } else if file_type.is_dir() {
                if prefix.is_empty() && skip_top.contains(&name.as_str()) {
                    continue;
                }
                stack.push((rel, entry.path()));
            } else if file_type.is_file() {
                files.push((rel, entry.path()));
            } else {
                return Err(WalkError::Special(rel));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// The permission bits (`0o7777`) of every regular file and folder under
/// `root`, by relative path; a folder's path ends with `/` (`out/`). Links
/// and special files are errors, as in [`list_files`].
pub fn entry_modes(root: &Path, limits: Limits) -> Result<BTreeMap<String, u32>, WalkError> {
    let mut out = BTreeMap::new();
    let mut entries_seen = 0usize;
    let mut stack = vec![(String::new(), root.to_path_buf())];
    while let Some((prefix, dir)) = stack.pop() {
        let shown = if prefix.is_empty() { "." } else { &prefix };
        let entries = fs::read_dir(&dir).map_err(|e| WalkError::Io(shown.to_string(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| WalkError::Io(shown.to_string(), e))?;
            entries_seen += 1;
            if entries_seen > limits.max_entries {
                return Err(WalkError::TooManyEntries(limits.max_entries));
            }
            let raw_name = entry.file_name();
            let rel_of = |name: &str| {
                if prefix.is_empty() {
                    name.to_string()
                } else {
                    format!("{prefix}/{name}")
                }
            };
            let name = match raw_name.to_str() {
                Some(name) if !name.chars().any(char::is_control) => name.to_string(),
                _ => {
                    return Err(WalkError::BadName(escape_controls(&rel_of(
                        &raw_name.to_string_lossy(),
                    ))));
                }
            };
            let rel = rel_of(&name);
            let meta =
                fs::symlink_metadata(entry.path()).map_err(|e| WalkError::Io(rel.clone(), e))?;
            let mode = meta.permissions().mode() & 0o7777;
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                return Err(WalkError::Link(rel));
            } else if file_type.is_dir() {
                out.insert(format!("{rel}/"), mode);
                stack.push((rel, entry.path()));
            } else if file_type.is_file() {
                out.insert(rel, mode);
            } else {
                return Err(WalkError::Special(rel));
            }
        }
    }
    Ok(out)
}

/// Contents of every regular file under `root`, by relative path. Each file
/// is opened from `root` without following a link ([`open_below`]): a
/// folder or file swapped for a link after the listing is an error, not a
/// read of what the link points at.
pub fn read_tree(root: &Path, limits: Limits) -> Result<BTreeMap<String, Vec<u8>>, WalkError> {
    let mut total = 0u64;
    let mut out = BTreeMap::new();
    for (rel, _) in list_files(root, limits, &[])? {
        let (content, _) = read_within(root, &rel, limits, total)?;
        total += content.len() as u64;
        out.insert(rel, content);
    }
    Ok(out)
}

/// Copies every regular file under `src` into `dst` (keeping the permission
/// bits) and returns the copied contents by relative path.
pub fn copy_tree(
    src: &Path,
    dst: &Path,
    limits: Limits,
    skip_top: &[&str],
) -> Result<BTreeMap<String, Vec<u8>>, WalkError> {
    let mut total = 0u64;
    let mut out = BTreeMap::new();
    for (rel, _) in list_files(src, limits, skip_top)? {
        let (content, mode) = read_within(src, &rel, limits, total)?;
        total += content.len() as u64;
        let target = dst.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| WalkError::Io(rel.clone(), e))?;
        }
        fs::write(&target, &content).map_err(|e| WalkError::Io(rel.clone(), e))?;
        fs::set_permissions(&target, fs::Permissions::from_mode(mode & 0o777))
            .map_err(|e| WalkError::Io(rel.clone(), e))?;
        out.insert(rel, content);
    }
    Ok(out)
}

/// The content and permission bits of the file `root/rel` of a walk, both
/// taken from one descriptor opened without following a link below `root`.
fn read_within(
    root: &Path,
    rel: &str,
    limits: Limits,
    used: u64,
) -> Result<(Vec<u8>, u32), WalkError> {
    let failed = |e: io::Error| WalkError::Io(rel.to_string(), e);
    let file = open_below(root, rel).map_err(failed)?;
    let mode = file.metadata().map_err(failed)?.permissions().mode();
    let content = read_capped_from(file, limits.max_bytes.saturating_sub(used)).map_err(|e| {
        if e.kind() == io::ErrorKind::FileTooLarge {
            WalkError::TooLarge(limits.max_bytes)
        } else {
            failed(e)
        }
    })?;
    Ok((content, mode))
}

/// The folder every temporary folder of rustport goes under:
/// `$XDG_CACHE_HOME/rustport/tmp` (an absolute `XDG_CACHE_HOME` only), else
/// `$HOME/.cache/rustport/tmp`. `rustport` and `tmp` are made 0700 and must be
/// real folders owned by this user.
///
/// Not the shared `/tmp`: cargo reads `.cargo/config.toml` and Claude Code
/// reads `CLAUDE.md` from every parent of their working folder, so a folder
/// another account can write on the way up would feed them settings.
pub fn temp_base() -> io::Result<PathBuf> {
    let cache = match std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir,
        _ => match std::env::var_os("HOME").map(PathBuf::from) {
            Some(home) if home.is_absolute() => home.join(".cache"),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "HOME이 절대 경로가 아니라 임시 폴더 위치를 정하지 못했습니다",
                ));
            }
        },
    };
    fs::create_dir_all(&cache)?;
    let base = cache.join("rustport");
    let tmp = base.join("tmp");
    for dir in [&base, &tmp] {
        private_dir(dir)?;
    }
    Ok(tmp)
}

/// Makes `dir` a 0700 folder of this user, or fails when it is a link,
/// not a folder, or owned by someone else.
fn private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = fs::symlink_metadata(dir)?;
    let mine = meta.uid() == rustix::process::geteuid().as_raw();
    if !meta.is_dir() || !mine {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "임시 폴더 기준 경로가 이 사용자의 폴더가 아닙니다: {}",
                escape_controls(&dir.to_string_lossy())
            ),
        ));
    }
    if meta.mode() & 0o077 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// A folder of rustport's own cache next to the temporary folders of
/// [`temp_base`]: `<cache>/rustport/<name>`, 0700 and this user's.
pub fn cache_dir(name: &str) -> io::Result<PathBuf> {
    let tmp = temp_base()?;
    let Some(base) = tmp.parent() else {
        return Err(io::Error::other(
            "임시 폴더 기준 경로에 상위 폴더가 없습니다",
        ));
    };
    let dir = base.join(name);
    private_dir(&dir)?;
    Ok(dir)
}

/// Writes `bytes` as the file `path` through no link at `path`: into a new
/// file beside it (a random name, made with `O_EXCL`), which is then
/// renamed over `path`. A link under that name is replaced by the file and
/// what it names stays as it was, where `fs::write` would write there. For
/// a file rustport writes again into a folder someone else may have filled
/// (`--replay`, issue #191). The folder of `path` is used as it is given,
/// and the file gets the permission bits `fs::write` gives a new one.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let mut new = tempfile::Builder::new()
        .prefix(".new-")
        .suffix(".tmp")
        .permissions(fs::Permissions::from_mode(0o666))
        .tempfile_in(folder)?;
    new.write_all(bytes)?;
    // A rename that fails gives the new file back, and dropping it removes
    // it.
    new.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// A new temporary folder (0700, random name starting with `prefix`) under
/// [`temp_base`].
pub fn temp_dir(prefix: &str) -> io::Result<TempDir> {
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(temp_base()?)
}

/// Removes a temporary folder. When the plain removal fails (a program took
/// write access away from one of its folders), gives the owner access back to
/// every folder and tries once more.
pub fn remove_temp(dir: TempDir) {
    let path = dir.path().to_path_buf();
    if dir.close().is_ok() {
        return;
    }
    let mut stack = vec![path.clone()];
    while let Some(folder) = stack.pop() {
        let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o700));
        if let Ok(entries) = fs::read_dir(&folder) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(entry.path());
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&path);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// Issue #206: a name that turns the direction of the text is no
    /// control character, so it gets past the check of names, and the one of
    /// a folder may be anything.
    #[test]
    fn why_a_walk_stopped_names_the_entry_in_visible_characters() {
        let name = || "a\u{202e}b/c\u{1b}[2J".to_string();
        let shown = "a\\u{202e}b/c\\u{1b}[2J";
        let gone = || io::Error::from(io::ErrorKind::NotFound);
        for (error, said) in [
            (
                WalkError::Link(name()),
                format!("링크는 다루지 않습니다: {shown}"),
            ),
            (
                WalkError::Special(name()),
                format!("일반 파일이나 폴더가 아닌 항목이 있습니다: {shown}"),
            ),
            (
                WalkError::Io(name(), gone()),
                format!("{shown}: {}", gone()),
            ),
        ] {
            assert_eq!(error.to_string(), said);
        }
    }

    #[test]
    fn read_capped_refuses_files_over_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        fs::write(&file, b"12345").unwrap();
        assert_eq!(read_capped(&file, 5).unwrap(), b"12345");
        let err = read_capped(&file, 4).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn read_capped_below_follows_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("src");
        write(&root.join("a/b.py"), "b");
        write(&dir.path().join("secret.py"), "SECRET");
        assert_eq!(read_capped_below(&root, "a/b.py", 10).unwrap(), b"b");
        std::os::unix::fs::symlink(dir.path().join("secret.py"), root.join("l.py")).unwrap();
        std::os::unix::fs::symlink(dir.path(), root.join("d")).unwrap();
        for rel in ["l.py", "d/secret.py", "../secret.py", "a/../l.py"] {
            let err = read_capped_below(&root, rel, 100).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{rel}: {err}");
        }
        // A link is reported as one, on the way and at the end.
        for rel in ["l.py", "d/secret.py"] {
            let err = read_capped_below(&root, rel, 100).unwrap_err();
            assert!(err.to_string().starts_with("link: "), "{rel}: {err}");
        }
        assert_eq!(
            read_capped_below(&root, "a/b.py", 0).unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
    }

    /// What rustport removes under a folder someone else may have made
    /// (`--target-dir`) is removed there, never where a link points.
    #[test]
    fn remove_file_below_follows_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("target");
        write(&root.join("release/bin"), "old");
        write(&dir.path().join("out/bin"), "KEEP");
        write(&dir.path().join("victim"), "KEEP");
        assert!(remove_file_below(&root, "release/bin").unwrap());
        assert!(!root.join("release/bin").exists());
        // Nothing there: the file, or a folder on the way.
        assert!(!remove_file_below(&root, "release/bin").unwrap());
        assert!(!remove_file_below(&root, "debug/bin").unwrap());

        // A link at the end is removed itself, not what it points at.
        std::os::unix::fs::symlink(dir.path().join("victim"), root.join("release/bin")).unwrap();
        assert!(remove_file_below(&root, "release/bin").unwrap());
        assert!(fs::symlink_metadata(root.join("release/bin")).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("victim")).unwrap(),
            "KEEP"
        );

        // A folder on the way that is a link is refused, the file kept.
        fs::remove_dir(root.join("release")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("out"), root.join("release")).unwrap();
        let err = remove_file_below(&root, "release/bin").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
        assert!(err.to_string().contains("link: "), "{err}");
        assert_eq!(
            fs::read_to_string(dir.path().join("out/bin")).unwrap(),
            "KEEP"
        );
        for rel in ["../victim", "release/../../victim", "", "/victim"] {
            assert!(remove_file_below(&root, rel).is_err(), "{rel}");
        }
        assert!(dir.path().join("victim").exists());
    }

    /// The files of a walk are read through descriptors from the root of
    /// the walk: a folder that became a link after it was listed is
    /// refused, not read through.
    #[test]
    fn tree_reads_follow_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        write(&root.join("a/f.txt"), "f");
        write(&dir.path().join("out/secret.txt"), "SECRET");
        fs::set_permissions(root.join("a/f.txt"), fs::Permissions::from_mode(0o640)).unwrap();
        let (content, mode) = read_within(&root, "a/f.txt", TREE_LIMITS, 0).unwrap();
        assert_eq!((content.as_slice(), mode & 0o777), (&b"f"[..], 0o640));

        std::os::unix::fs::symlink(dir.path().join("out"), root.join("d")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("out/secret.txt"), root.join("a/l.txt"))
            .unwrap();
        for rel in ["d/secret.txt", "a/l.txt"] {
            match read_within(&root, rel, TREE_LIMITS, 0) {
                Err(WalkError::Io(shown, e)) => {
                    assert_eq!(shown, rel);
                    assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{rel}: {e}");
                }
                other => panic!("{rel}: the link was followed: {other:?}"),
            }
        }
        // The cap of a walk still applies.
        let small = Limits {
            max_entries: 10,
            max_bytes: 3,
        };
        assert!(matches!(
            read_within(&root, "a/f.txt", small, 3),
            Err(WalkError::TooLarge(3))
        ));

        // Whole walks behave as before: contents, and modes for a copy.
        fs::remove_file(root.join("d")).unwrap();
        fs::remove_file(root.join("a/l.txt")).unwrap();
        let copy = dir.path().join("copy");
        fs::create_dir(&copy).unwrap();
        let copied = copy_tree(&root, &copy, TREE_LIMITS, &[]).unwrap();
        assert_eq!(copied, read_tree(&root, TREE_LIMITS).unwrap());
        let mode = fs::metadata(copy.join("a/f.txt"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o640);
    }

    #[test]
    fn open_below_opens_regular_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("case");
        write(&root.join("a/in.txt"), "in");
        write(&dir.path().join("out/secret"), "SECRET");
        let mut text = String::new();
        open_below(&root, "a/in.txt")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "in");
        // A folder link on the way, a file link at the end, a folder and a
        // FIFO (which a plain open would wait on) are all refused.
        std::os::unix::fs::symlink(dir.path().join("out"), root.join("d")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("out/secret"), root.join("l")).unwrap();
        let fifo = std::ffi::CString::new(root.join("fifo").to_str().unwrap()).unwrap();
        // SAFETY: a plain system call on a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        for rel in ["d/secret", "l", "a", "fifo", "a/in.txt/x"] {
            let err = open_below(&root, rel).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{rel}: {err}");
        }
        assert_eq!(
            open_below(&root, "a/none").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        // A folder that may only be passed through (no read permission) is
        // passed through, as a plain path would. Root passes any folder, so
        // this bites only where the tests run as an ordinary user.
        fs::set_permissions(root.join("a"), fs::Permissions::from_mode(0o111)).unwrap();
        let opened = open_below(&root, "a/in.txt").map(|_| ());
        fs::set_permissions(root.join("a"), fs::Permissions::from_mode(0o755)).unwrap();
        opened.unwrap();
    }

    #[test]
    fn list_files_sorts_nested_paths_and_skips_top_folders() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("b.txt"), "b");
        write(&dir.path().join("a/z.txt"), "z");
        write(&dir.path().join("target/x"), "x");
        write(&dir.path().join("sub/target/y"), "y");
        let names: Vec<String> = list_files(dir.path(), TREE_LIMITS, &["target"])
            .unwrap()
            .into_iter()
            .map(|(rel, _)| rel)
            .collect();
        assert_eq!(names, ["a/z.txt", "b.txt", "sub/target/y"]);
    }

    #[test]
    fn walks_refuse_links_and_limits() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("a.txt"), "aaaa");
        write(&dir.path().join("b.txt"), "bbbb");
        let small = Limits {
            max_entries: 10,
            max_bytes: 6,
        };
        assert!(matches!(
            read_tree(dir.path(), small),
            Err(WalkError::TooLarge(6))
        ));
        let few = Limits {
            max_entries: 1,
            max_bytes: 100,
        };
        assert!(matches!(
            read_tree(dir.path(), few),
            Err(WalkError::TooManyEntries(1))
        ));
        std::os::unix::fs::symlink("/etc/hostname", dir.path().join("link")).unwrap();
        assert!(matches!(
            read_tree(dir.path(), TREE_LIMITS),
            Err(WalkError::Link(name)) if name == "link"
        ));
    }

    #[test]
    fn copy_tree_copies_contents_and_exec_bits() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        write(&src.path().join("run.sh"), "echo hi\n");
        fs::set_permissions(src.path().join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        write(&src.path().join("data/한글.txt"), "가나다\n");
        let copied = copy_tree(src.path(), dst.path(), TREE_LIMITS, &[]).unwrap();
        assert_eq!(copied.len(), 2);
        assert_eq!(
            fs::read_to_string(dst.path().join("data/한글.txt")).unwrap(),
            "가나다\n"
        );
        let mode = fs::metadata(dst.path().join("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    /// What rustport writes again into a folder someone else may have
    /// filled goes there as a new file, never where a link points
    /// (issue #191).
    #[test]
    fn replace_file_writes_through_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("replay");
        fs::create_dir(&folder).unwrap();
        let victim = dir.path().join("victim");
        fs::write(&victim, "KEEP").unwrap();
        let bits = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

        // A new file, with the bits `fs::write` gives one.
        let plain = folder.join("plain.json");
        replace_file(&plain, b"one").unwrap();
        assert_eq!(fs::read(&plain).unwrap(), b"one");
        fs::write(folder.join("written"), "x").unwrap();
        assert_eq!(bits(&plain), bits(&folder.join("written")));
        // A file under the name is replaced.
        replace_file(&plain, b"two").unwrap();
        assert_eq!(fs::read(&plain).unwrap(), b"two");

        // A link to a file: the link is replaced and the file stays.
        let link = folder.join("link.json");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        replace_file(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_file());
        assert_eq!(fs::read(&link).unwrap(), b"new");
        assert_eq!(fs::read(&victim).unwrap(), b"KEEP");

        // A link to nothing: no file is made where it points.
        let nowhere = dir.path().join("nowhere");
        let dangling = folder.join("dangling.json");
        std::os::unix::fs::symlink(&nowhere, &dangling).unwrap();
        replace_file(&dangling, b"new").unwrap();
        assert!(fs::symlink_metadata(&dangling).unwrap().is_file());
        assert!(fs::symlink_metadata(&nowhere).is_err());

        // A folder under the name fails, and the new file does not stay.
        let taken = folder.join("taken.json");
        fs::create_dir(&taken).unwrap();
        assert!(replace_file(&taken, b"new").is_err());
        assert!(taken.is_dir());
        let mut names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "dangling.json",
                "link.json",
                "plain.json",
                "taken.json",
                "written"
            ]
        );
    }

    #[test]
    fn private_dir_makes_folders_0700_and_refuses_links() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("open");
        fs::create_dir(&open).unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).unwrap();
        private_dir(&open).unwrap();
        assert_eq!(fs::metadata(&open).unwrap().mode() & 0o777, 0o700);
        let fresh = dir.path().join("fresh");
        private_dir(&fresh).unwrap();
        assert_eq!(fs::metadata(&fresh).unwrap().mode() & 0o777, 0o700);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&open, &link).unwrap();
        let err = private_dir(&link).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        let file = dir.path().join("file");
        fs::write(&file, "x").unwrap();
        assert!(private_dir(&file).is_err());
    }

    #[test]
    fn remove_temp_removes_locked_folders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        write(&path.join("locked/inner.txt"), "x");
        fs::set_permissions(path.join("locked"), fs::Permissions::from_mode(0o500)).unwrap();
        remove_temp(dir);
        assert!(!path.exists());
    }
}
