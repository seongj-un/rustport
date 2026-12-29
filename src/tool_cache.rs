//! The programs rustport builds on this machine and keeps in its cache: the
//! Go frontend and the frontends that run on the JVM. Each lies in a folder
//! named after its sources and the version of what built it, so a changed
//! frontend or another toolchain builds a new one. `what` is how messages
//! name the program (`Go 프런트엔드`).

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::fsutil;
use crate::text::show_path;

/// Largest source file hashed for the cache key.
const MAX_SOURCE: u64 = 1024 * 1024;

/// The files of `dir` that make the program, sorted. `needed` is one of
/// them.
pub(crate) fn sources(
    what: &str,
    dir: &Path,
    keep: impl Fn(&str) -> bool,
    needed: &str,
) -> Result<Vec<String>, Error> {
    let entries = fs::read_dir(dir).map_err(|e| {
        Error::failed(format!(
            "{what} 폴더를 읽지 못했습니다: {}: {e}",
            show_path(dir)
        ))
    })?;
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| keep(name))
        .collect();
    names.sort();
    if !names.iter().any(|n| n == needed) {
        return Err(Error::failed(format!(
            "{what}가 없습니다: {}",
            show_path(&dir.join(needed))
        )));
    }
    Ok(names)
}

/// The name of the program's folder in the cache: the version of what builds
/// it, and its sources by name and content.
pub(crate) fn key(
    what: &str,
    dir: &Path,
    names: &[String],
    version: &str,
) -> Result<String, Error> {
    let mut hasher = Sha256::new();
    hasher.update(version.as_bytes());
    hasher.update([0]);
    for name in names {
        let bytes = fsutil::read_capped(&dir.join(name), MAX_SOURCE)
            .map_err(|e| Error::failed(format!("{what} 파일을 읽지 못했습니다: {name}: {e}")))?;
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().take(12).map(|b| format!("{b:02x}")).collect())
}

/// Puts the finished file `built` into the cache as `binary`: under a
/// temporary name first, then given its own. A reader never sees half a
/// file, and two builds at once both end in the one that was there first.
pub(crate) fn store(what: &str, built: &Path, binary: &Path) -> Result<(), Error> {
    let slot = binary.parent().unwrap_or(binary);
    let failed = |e| not_cached(what, slot, &e);
    match fs::create_dir(slot) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(failed(e)),
    }
    fs::set_permissions(slot, fs::Permissions::from_mode(0o700)).map_err(failed)?;
    let partial = slot.join(partial_name());
    let bytes = fs::read(built).map_err(failed)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(failed)?;
    file.write_all(&bytes).map_err(failed)?;
    file.sync_all().map_err(failed)?;
    drop(file);
    fs::set_permissions(&partial, fs::Permissions::from_mode(0o700)).map_err(failed)?;
    publish(what, &partial, binary)
}

fn not_cached(what: &str, slot: &Path, e: &std::io::Error) -> Error {
    Error::failed(format!(
        "{what}를 캐시에 넣지 못했습니다: {}: {e}",
        show_path(slot)
    ))
}

/// Whether the cache holds the program. Something else under its name (a
/// link, another user's file, one others may write) is an error.
pub(crate) fn holds(what: &str, binary: &Path) -> Result<bool, Error> {
    let Ok(meta) = fs::symlink_metadata(binary) else {
        return Ok(false);
    };
    let mine = meta.uid() == rustix::process::geteuid().as_raw();
    if meta.is_file() && mine && meta.mode() & 0o022 == 0 {
        return Ok(true);
    }
    Err(Error::failed(format!(
        "캐시의 {what}가 이 사용자의 일반 파일이 아닙니다: {}",
        show_path(binary)
    )))
}

/// Puts the finished file `partial` into the cache as `binary`, unless
/// another build got there first ([`name_once`]). What is under the name
/// then may be another's, so it is checked as before a build.
fn publish(what: &str, partial: &Path, binary: &Path) -> Result<(), Error> {
    let slot = binary.parent().unwrap_or(binary);
    name_once(partial, binary).map_err(|e| not_cached(what, slot, &e))?;
    if holds(what, binary)? {
        return Ok(());
    }
    Err(not_cached(what, slot, &std::io::ErrorKind::NotFound.into()))
}

/// Gives the finished file `partial` the name `binary`, unless another
/// build got there first: then that one stays and `partial` is removed.
///
/// A rename would put a new file in the place of the old one. A run that
/// found the old one builds its Landlock rules on that file, not on its
/// name, so with the file replaced before the run starts, the kernel
/// refuses to execute what is now under the name ("Permission denied",
/// issue #123: parallel tests on a runner whose cache is empty). On a
/// file system without hard links a name already there stays as well (that
/// is reported first); only a name still free is given by a rename, so
/// there two builds ending at the same moment may still replace a file.
fn name_once(partial: &Path, binary: &Path) -> std::io::Result<()> {
    match fs::hard_link(partial, binary) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return fs::rename(partial, binary),
    }
    fs::remove_file(partial)
}

/// The name of a program on its way into the cache, new on every
/// call: two builds at once, in two processes or in two threads of one
/// (parallel tests), never write the same file. With the process id
/// alone, the second thread's `create_new` failed with "File exists".
fn partial_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "extract.{}.{}.partial",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHAT: &str = "Go 프런트엔드";

    /// Issue #123: a build that ends second leaves the binary of the
    /// first in place, the same file (inode), so the rules a run has
    /// built on it still name what it executes.
    #[test]
    fn a_second_build_leaves_the_cached_binary_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("extract");
        let add = |name: &str, text: &str| {
            let partial = dir.path().join(name);
            fs::write(&partial, text).unwrap();
            fs::set_permissions(&partial, fs::Permissions::from_mode(0o700)).unwrap();
            publish(WHAT, &partial, &binary).unwrap();
        };
        assert!(!holds(WHAT, &binary).unwrap());
        add("extract.1.0.partial", "first");
        assert!(holds(WHAT, &binary).unwrap());
        let first = fs::symlink_metadata(&binary).unwrap();

        add("extract.1.1.partial", "second");
        assert!(holds(WHAT, &binary).unwrap());
        let second = fs::symlink_metadata(&binary).unwrap();
        assert_eq!(second.ino(), first.ino(), "the cached file was replaced");
        assert_eq!(fs::read_to_string(&binary).unwrap(), "first");
        assert_eq!(second.nlink(), 1);
        let left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["extract"]);
    }

    /// A cached binary that others may write is refused: what they put in
    /// it would run. One they may read or run is taken.
    #[test]
    fn a_cached_binary_others_may_write_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("extract");
        fs::write(&binary, "built").unwrap();
        for (mode, taken) in [
            (0o700, true),
            (0o755, true),
            (0o720, false),
            (0o702, false),
            (0o722, false),
        ] {
            fs::set_permissions(&binary, fs::Permissions::from_mode(mode)).unwrap();
            let found = holds(WHAT, &binary);
            assert_eq!(found.is_ok(), taken, "{mode:o}");
        }
    }

    /// What is under the binary's name and is not this user's own regular
    /// file is refused, also when it appears while a build runs.
    #[test]
    fn a_cached_name_that_is_a_link_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("extract");
        let target = dir.path().join("elsewhere");
        fs::write(&target, "kept").unwrap();
        std::os::unix::fs::symlink(&target, &binary).unwrap();
        let partial = dir.path().join("extract.1.0.partial");
        fs::write(&partial, "built").unwrap();

        let error = publish(WHAT, &partial, &binary).unwrap_err().to_string();
        assert!(error.contains("일반 파일이 아닙니다"), "{error}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "kept");
    }

    #[test]
    fn partial_names_differ_across_threads_of_one_process() {
        let names: Vec<String> = (0..4)
            .map(|_| std::thread::spawn(partial_name))
            .map(|t| t.join().unwrap())
            .chain([partial_name(), partial_name()])
            .collect();
        let unique: std::collections::BTreeSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        let pid = format!("extract.{}.", std::process::id());
        assert!(
            names
                .iter()
                .all(|n| n.starts_with(&pid) && n.ends_with(".partial"))
        );
    }

    /// The key follows the version, and the name and content of each source;
    /// a file `keep` leaves out changes nothing.
    #[test]
    fn a_key_follows_the_version_and_the_sources() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
        let read = |version: &str| {
            let names = sources(WHAT, dir.path(), |n| n.ends_with(".go"), "main.go").unwrap();
            (key(WHAT, dir.path(), &names, version).unwrap(), names)
        };
        write("main.go", "package main");
        write("a.go", "x");
        write("notes.txt", "1");
        let (first, names) = read("go1.27.5");
        assert_eq!(names, ["a.go", "main.go"]);
        assert_eq!(first.len(), 24);
        write("notes.txt", "2");
        assert_eq!(read("go1.27.5").0, first);
        assert_ne!(read("go1.27.6").0, first);
        write("a.go", "y");
        let changed = read("go1.27.5").0;
        assert_ne!(changed, first);
        fs::rename(dir.path().join("a.go"), dir.path().join("b.go")).unwrap();
        assert_ne!(read("go1.27.5").0, changed);
    }

    #[test]
    fn a_folder_without_the_program_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.go"), "x").unwrap();
        let read = |at: &Path| sources(WHAT, at, |n| n.ends_with(".go"), "main.go").unwrap_err();
        let error = read(dir.path()).to_string();
        assert!(error.contains("Go 프런트엔드가 없습니다"), "{error}");
        assert!(error.contains("main.go"), "{error}");
        let error = read(&dir.path().join("none")).to_string();
        assert!(
            error.contains("Go 프런트엔드 폴더를 읽지 못했습니다"),
            "{error}"
        );
    }
}
