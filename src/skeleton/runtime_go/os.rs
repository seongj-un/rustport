//! Go's `os`: arguments, exit, the standard streams, environment, reading
//! files, and the file-changing functions under names of their own
//! starting with `rt_` (stage 4 decision 7).
//!
//! - Go does not buffer `os.Stdout` or `os.Stderr`: every write here goes
//!   out at once, so the two interleave as in the original. Buffering is
//!   `bufio.Writer`'s, which `os.Exit` does not flush.
//! - Errors are `*os.PathError` with Go's text: `open x: no such file or
//!   directory`.
//! - The permission arguments go to the system as Go's `syscallMode`
//!   makes them: the nine permission bits, and setuid, setgid and sticky
//!   only for Go's own mode bits (the umask applies, as in Go).

use std::fs as sfs;
use std::io::{Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

use super::errors::{self, Error, ErrorValue};
use super::io::{Reader, Writer};

/// `os.FileMode` (`fs.FileMode`): the permission bits.
pub type FileMode = u32;

/// `os.ModePerm`.
pub const MODE_PERM: FileMode = 0o777;

/// `os.ModeSetuid`, `os.ModeSetgid`, `os.ModeSticky`: Go's own bits, not
/// the Unix 0o4000, 0o2000, 0o1000.
pub const MODE_SETUID: FileMode = 1 << 23;
pub const MODE_SETGID: FileMode = 1 << 22;
pub const MODE_STICKY: FileMode = 1 << 20;

/// Go's `syscallMode`: what `os.OpenFile`, `os.WriteFile` and `os.Mkdir`
/// pass to the system. The nine permission bits, and the Unix setuid,
/// setgid and sticky bits only for Go's own [`MODE_SETUID`],
/// [`MODE_SETGID`], [`MODE_STICKY`]: `0o4755` makes a 0755 file in Go, not
/// a setuid one (issue #55).
fn syscall_mode(perm: FileMode) -> u32 {
    let mut mode = perm & MODE_PERM;
    for (go_bit, unix_bit) in [
        (MODE_SETUID, 0o4000),
        (MODE_SETGID, 0o2000),
        (MODE_STICKY, 0o1000),
    ] {
        if perm & go_bit != 0 {
            mode |= unix_bit;
        }
    }
    mode
}

// Issue #71: the most permission bits the program may give a file it
// makes (`O_CREATE`) and a folder, from what the rules read in the Go
// original (the bits any of its calls can give; `None` where a value
// could not be followed), as the Unix bits the system gets (issue #79:
// sticky is 0o1000, as in the recordings the safety net reads).
// `src/main.rs` sets them before anything else runs; a later call changes
// nothing. Not public: the prompt outline shows only public items.
struct ModeCaps {
    file: Option<FileMode>,
    folder: Option<FileMode>,
}

static MODE_CAPS: std::sync::OnceLock<ModeCaps> = std::sync::OnceLock::new();

// The first call sets the caps for good (`src/main.rs` makes it first).
pub(crate) fn seal_mode_caps(file: Option<FileMode>, folder: Option<FileMode>) {
    let _ = MODE_CAPS.set(ModeCaps { file, folder });
}

// Whether `mode`, as the system gets it, has a bit the Unix `cap` lacks.
pub(crate) fn past_cap(mode: FileMode, cap: Option<FileMode>) -> bool {
    cap.is_some_and(|cap| syscall_mode(mode) & !cap != 0)
}

// Refuses `perm` past its kind's cap right before the system call, as a
// `*PathError`: `open out.txt: permission bits 0777 are more than the
// original program gives (0644)`.
fn check_mode(op: &str, name: &str, perm: FileMode, folder: bool) -> Result<(), Error> {
    let caps = MODE_CAPS.get_or_init(|| ModeCaps {
        file: None,
        folder: None,
    });
    let cap = if folder { caps.folder } else { caps.file };
    if !past_cap(perm, cap) {
        return Ok(());
    }
    Err(Error::new(PathError {
        op: op.into(),
        path: name.into(),
        err: errors::new(&format!(
            "permission bits {:04o} are more than the original program gives ({:04o})",
            syscall_mode(perm),
            cap.unwrap_or_default()
        )),
    }))
}

/// `os.O_RDONLY` and the other flags of `os.OpenFile` (linux values).
pub const O_RDONLY: i64 = 0x0;
pub const O_WRONLY: i64 = 0x1;
pub const O_RDWR: i64 = 0x2;
pub const O_CREATE: i64 = 0x40;
pub const O_EXCL: i64 = 0x80;
pub const O_TRUNC: i64 = 0x200;
pub const O_APPEND: i64 = 0x400;

/// `os.Args`: the program and its arguments.
pub fn args() -> Vec<String> {
    std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// `os.Exit(code)`: ends the program now; buffered writers are not
/// flushed and deferred calls do not run, as in Go.
pub fn exit(code: i64) -> ! {
    std::process::exit(code as i32)
}

/// `os.Getenv(key)`: empty when not set.
pub fn getenv(key: &str) -> String {
    lookup_env(key).unwrap_or_default()
}

/// `os.LookupEnv(key)`: Go's `(value, ok)` as an `Option`.
pub fn lookup_env(key: &str) -> Option<String> {
    std::env::var_os(key).map(|v| v.to_string_lossy().into_owned())
}

/// A system error number with Go's text (`syscall.Errno`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Errno(pub i32);

impl Errno {
    fn text(self) -> String {
        let s = match self.0 {
            1 => "operation not permitted",
            2 => "no such file or directory",
            5 => "input/output error",
            9 => "bad file descriptor",
            12 => "cannot allocate memory",
            13 => "permission denied",
            16 => "device or resource busy",
            17 => "file exists",
            20 => "not a directory",
            21 => "is a directory",
            22 => "invalid argument",
            24 => "too many open files",
            26 => "text file busy",
            27 => "file too large",
            28 => "no space left on device",
            30 => "read-only file system",
            31 => "too many links",
            32 => "broken pipe",
            36 => "file name too long",
            39 => "directory not empty",
            40 => "too many levels of symbolic links",
            122 => "disk quota exceeded",
            n => return format!("errno {n}"),
        };
        s.to_string()
    }
}

impl ErrorValue for Errno {
    fn error(&self) -> String {
        self.text()
    }
    fn is(&self, target: &Error) -> bool {
        match self.0 {
            1 | 13 => target.ptr_eq(&err_permission()),
            17 | 39 => target.ptr_eq(&err_exist()),
            2 => target.ptr_eq(&err_not_exist()),
            _ => false,
        }
    }
    fn equal(&self, other: &dyn ErrorValue) -> bool {
        let any: &dyn std::any::Any = other;
        any.downcast_ref::<Errno>() == Some(self)
    }
    fn type_name(&self) -> String {
        "syscall.Errno".into()
    }
}

/// `*os.PathError` (`*fs.PathError`): `op path: err`.
#[derive(Debug, Clone)]
pub struct PathError {
    pub op: String,
    pub path: String,
    pub err: Error,
}

impl ErrorValue for PathError {
    fn error(&self) -> String {
        format!("{} {}: {}", self.op, self.path, self.err.error())
    }
    fn unwrap(&self) -> Option<Error> {
        Some(self.err.clone())
    }
    fn type_name(&self) -> String {
        "*fs.PathError".into()
    }
}

fn errno_of(e: &std::io::Error) -> Error {
    match e.raw_os_error() {
        Some(n) => Error::new(Errno(n)),
        None => errors::new(&e.to_string()),
    }
}

fn path_error(op: &str, path: &str, e: &std::io::Error) -> Error {
    Error::new(PathError {
        op: op.into(),
        path: path.into(),
        err: errno_of(e),
    })
}

/// `os.ErrNotExist` (`fs.ErrNotExist`).
pub fn err_not_exist() -> Error {
    errors::sentinel("fs.ErrNotExist", "file does not exist")
}

/// `os.ErrExist`.
pub fn err_exist() -> Error {
    errors::sentinel("fs.ErrExist", "file already exists")
}

/// `os.ErrPermission`.
pub fn err_permission() -> Error {
    errors::sentinel("fs.ErrPermission", "permission denied")
}

/// `os.ErrClosed`.
pub fn err_closed() -> Error {
    errors::sentinel("fs.ErrClosed", "file already closed")
}

/// Go's `underlyingErrorIs`: through a `*PathError` only.
fn underlying_is(err: &Error, target: &Error) -> bool {
    let inner = match err.downcast_ref::<PathError>() {
        Some(p) => p.err.clone(),
        None => err.clone(),
    };
    if inner == *target {
        return true;
    }
    inner.downcast_ref::<Errno>().is_some_and(|e| e.is(target))
}

/// `os.IsNotExist(err)`.
pub fn is_not_exist(err: &Error) -> bool {
    underlying_is(err, &err_not_exist())
}

/// `os.IsExist(err)`.
pub fn is_exist(err: &Error) -> bool {
    underlying_is(err, &err_exist())
}

#[derive(Debug)]
enum Handle {
    Stdin,
    Stdout,
    Stderr,
    Disk(Option<sfs::File>),
}

/// `*os.File`: a standard stream or an open file.
#[derive(Debug)]
pub struct File {
    handle: Handle,
    name: String,
}

/// `os.Stdin`.
pub fn stdin() -> File {
    File {
        handle: Handle::Stdin,
        name: "/dev/stdin".into(),
    }
}

/// `os.Stdout`.
pub fn stdout() -> File {
    File {
        handle: Handle::Stdout,
        name: "/dev/stdout".into(),
    }
}

/// `os.Stderr`.
pub fn stderr() -> File {
    File {
        handle: Handle::Stderr,
        name: "/dev/stderr".into(),
    }
}

impl File {
    /// `f.Name()`.
    pub fn name(&self) -> String {
        self.name.clone()
    }

    /// `f.Close()`: the second close is `close x: file already closed`.
    pub fn close(&mut self) -> Result<(), Error> {
        match &mut self.handle {
            Handle::Disk(file) => match file.take() {
                Some(f) => {
                    drop(f);
                    Ok(())
                }
                None => Err(Error::new(PathError {
                    op: "close".into(),
                    path: self.name.clone(),
                    err: err_closed(),
                })),
            },
            // Closing a standard stream is outside stage 4.
            _ => Ok(()),
        }
    }

    /// `f.WriteString(s)`.
    pub fn write_string(&mut self, s: &str) -> (usize, Option<Error>) {
        Writer::write(self, s.as_bytes())
    }

    fn closed(&self, op: &str) -> Error {
        Error::new(PathError {
            op: op.into(),
            path: self.name.clone(),
            err: err_closed(),
        })
    }
}

// Go reads os.Stdin straight from the system, so a `bufio.Scanner` and a
// `fmt.Scan` on it take turns at what neither has read yet. `std::io::stdin`
// has a buffer of its own between them, which ends a read early where Go's
// does not, so this reads the descriptor itself.
fn read_stdin(p: &mut [u8]) -> std::io::Result<usize> {
    static STDIN: std::sync::OnceLock<sfs::File> = std::sync::OnceLock::new();
    let mut file = match STDIN.get() {
        Some(file) => file,
        None => {
            let own = std::io::stdin().as_fd().try_clone_to_owned()?;
            STDIN.get_or_init(|| sfs::File::from(own))
        }
    };
    loop {
        match file.read(p) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            done => return done,
        }
    }
}

impl Reader for File {
    /// `f.Read(p)`: `(0, io.EOF)` at the end.
    fn read(&mut self, p: &mut [u8]) -> (usize, Option<Error>) {
        if p.is_empty() {
            return (0, None);
        }
        let result = match &mut self.handle {
            Handle::Stdin => read_stdin(p),
            Handle::Disk(Some(f)) => f.read(p),
            Handle::Disk(None) => return (0, Some(self.closed("read"))),
            Handle::Stdout | Handle::Stderr => {
                return (
                    0,
                    Some(path_error(
                        "read",
                        &self.name,
                        &std::io::Error::from_raw_os_error(9),
                    )),
                );
            }
        };
        match result {
            Ok(0) => (0, Some(super::io::eof())),
            Ok(n) => (n, None),
            Err(e) => (0, Some(path_error("read", &self.name, &e))),
        }
    }
}

impl Writer for File {
    /// `f.Write(p)`: written at once.
    fn write(&mut self, p: &[u8]) -> (usize, Option<Error>) {
        let result = match &mut self.handle {
            Handle::Stdout => {
                let mut out = std::io::stdout().lock();
                out.write_all(p).and_then(|()| out.flush())
            }
            Handle::Stderr => {
                let mut out = std::io::stderr().lock();
                out.write_all(p).and_then(|()| out.flush())
            }
            Handle::Disk(Some(f)) => f.write_all(p),
            Handle::Disk(None) => return (0, Some(self.closed("write"))),
            Handle::Stdin => Err(std::io::Error::from_raw_os_error(9)),
        };
        match result {
            Ok(()) => (p.len(), None),
            Err(e) => (0, Some(path_error("write", &self.name, &e))),
        }
    }
}

/// `os.Open(name)`: for reading.
pub fn open(name: &str) -> Result<File, Error> {
    match sfs::File::open(name) {
        Ok(f) => Ok(File {
            handle: Handle::Disk(Some(f)),
            name: name.into(),
        }),
        Err(e) => Err(path_error("open", name, &e)),
    }
}

/// `os.ReadFile(name)`.
pub fn read_file(name: &str) -> Result<Vec<u8>, Error> {
    let mut f = sfs::File::open(name).map_err(|e| path_error("open", name, &e))?;
    let mut data = Vec::new();
    f.read_to_end(&mut data)
        .map_err(|e| path_error("read", name, &e))?;
    Ok(data)
}

/// `os.OpenFile(name, flag, perm)`.
pub fn rt_open_file(name: &str, flag: i64, perm: FileMode) -> Result<File, Error> {
    let mut opts = sfs::OpenOptions::new();
    match flag & 0x3 {
        O_WRONLY => opts.write(true),
        O_RDWR => opts.read(true).write(true),
        _ => opts.read(true),
    };
    if flag & O_APPEND != 0 {
        opts.append(true);
    }
    if flag & O_CREATE != 0 {
        if flag & O_EXCL != 0 {
            opts.create_new(true);
        } else {
            opts.create(true);
        }
    }
    if flag & O_TRUNC != 0 {
        opts.truncate(true);
    }
    if flag & O_CREATE != 0 {
        check_mode("open", name, perm, false)?;
    }
    opts.mode(syscall_mode(perm));
    match opts.open(name) {
        Ok(f) => Ok(File {
            handle: Handle::Disk(Some(f)),
            name: name.into(),
        }),
        Err(e) => Err(path_error("open", name, &e)),
    }
}

/// `os.Create(name)`: `O_RDWR|O_CREATE|O_TRUNC`, mode 0666.
pub fn rt_create(name: &str) -> Result<File, Error> {
    rt_open_file(name, O_RDWR | O_CREATE | O_TRUNC, 0o666)
}

/// `os.WriteFile(name, data, perm)`.
pub fn rt_write_file(name: &str, data: &[u8], perm: FileMode) -> Result<(), Error> {
    let mut f = rt_open_file(name, O_WRONLY | O_CREATE | O_TRUNC, perm)?;
    let (_, err) = Writer::write(&mut f, data);
    let closed = f.close();
    match err {
        Some(e) => Err(e),
        None => closed,
    }
}

/// `os.Mkdir(name, perm)`.
pub fn rt_mkdir(name: &str, perm: FileMode) -> Result<(), Error> {
    check_mode("mkdir", name, perm, true)?;
    sfs::DirBuilder::new()
        .mode(syscall_mode(perm))
        .create(name)
        .map_err(|e| path_error("mkdir", name, &e))
}

/// `os.MkdirAll(path, perm)`: Go's steps: nothing when the folder is
/// there, `mkdir path: not a directory` when a file is, else the parent
/// first.
pub fn rt_mkdir_all(path: &str, perm: FileMode) -> Result<(), Error> {
    match sfs::metadata(path) {
        Ok(m) if m.is_dir() => return Ok(()),
        Ok(_) => {
            return Err(Error::new(PathError {
                op: "mkdir".into(),
                path: path.into(),
                err: Error::new(Errno(20)),
            }));
        }
        Err(_) => {}
    }
    let bytes = path.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1] == b'/' {
        i -= 1;
    }
    let mut j = i;
    while j > 0 && bytes[j - 1] != b'/' {
        j -= 1;
    }
    if j > 1 {
        rt_mkdir_all(&path[..j - 1], perm)?;
    }
    match rt_mkdir(path, perm) {
        Ok(()) => Ok(()),
        Err(e) => match sfs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => Ok(()),
            _ => Err(e),
        },
    }
}
