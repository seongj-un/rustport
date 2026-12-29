//! `java.nio.file.Files`.
//!
//! A file that cannot be opened is a `NoSuchFileException`, an
//! `AccessDeniedException` or another `FileSystemException`. Text is UTF-8;
//! what is not is a `MalformedInputException` here, where a `FileReader`
//! reads U+FFFD. `newBufferedReader` and the functions like it take no
//! `Charset`: it could only be UTF-8.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};

use super::StandardOpenOption::{self, *};
use super::exceptions::{illegal_argument, io_error, system_text};
use super::input_stream::Most;
use super::output_stream_writer::both;
use super::{
    Array, ArrayList, BufferedReader, BufferedWriter, FileOutputStream, InputStream,
    InputStreamReader, JString, List, Object, OrThrow, OutputStreamWriter, Path, Stream, Throwable,
    Value, attempt, disk, utf8,
};

const ACCESS_DENIED: i32 = 13;
/// A link that leads to itself.
const LOOP: i32 = if cfg!(target_os = "linux") { 40 } else { 62 };

fn failed(path: &Path, e: &io::Error) -> Throwable {
    let more = " or unable to access attributes of symbolic link";
    let (kind, reason) = match e.kind() {
        ErrorKind::NotFound => ("NoSuchFile", None),
        ErrorKind::AlreadyExists => ("FileAlreadyExists", None),
        _ if e.raw_os_error() == Some(ACCESS_DENIED) => ("AccessDenied", None),
        _ if e.raw_os_error() == Some(LOOP) => ("FileSystem", Some(system_text(e) + more)),
        _ => ("FileSystem", Some(system_text(e))),
    };
    let class = ["java.nio.file.", kind, "Exception"].concat();
    Throwable::for_files(&class, path.to_jstring(), None::<JString>, reason)
}

/// The path for the system: the empty one is the current folder.
fn place(path: &Path) -> String {
    match path.to_jstring() {
        path if path.is_empty() => ".".to_string(),
        path => path.to_string(),
    }
}

fn stat(path: &Path) -> io::Result<fs::Metadata> {
    disk::stat(&path.to_jstring())
}

/// Nothing stands below a file.
fn is_missing(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// `Files.exists(path)`.
pub fn exists(path: &Path) -> bool {
    stat(path).is_ok()
}

/// `Files.notExists(path)`: `false` also when that cannot be known.
pub fn not_exists(path: &Path) -> bool {
    stat(path).is_err_and(|e| is_missing(&e))
}

/// `Files.isDirectory(path)`.
pub fn is_directory(path: &Path) -> bool {
    stat(path).is_ok_and(|what| what.is_dir())
}

/// `Files.isRegularFile(path)`.
pub fn is_regular_file(path: &Path) -> bool {
    stat(path).is_ok_and(|what| what.is_file())
}

/// `Files.size(path)`: how many bytes the file has.
pub fn size(path: &Path) -> Result<i64, Throwable> {
    match stat(path) {
        Ok(what) => Ok(what.len() as i64),
        Err(e) if is_missing(&e) => Err(failed(path, &ErrorKind::NotFound.into())),
        Err(e) => Err(failed(path, &e)),
    }
}

fn open(path: &Path) -> Result<fs::File, Throwable> {
    fs::File::open(place(path)).map_err(|e| failed(path, &e))
}

pub(super) fn open_to_read(path: &Path) -> Result<InputStream, Throwable> {
    Ok(InputStream::of_file(open(path)?, path.to_jstring()))
}

/// All bytes of a file: `OutOfMemoryError` for more than an array holds.
pub(super) fn bytes(path: &Path, most: Most) -> Result<Vec<u8>, Throwable> {
    let file = open(path)?;
    let length = file.metadata().map_err(|e| io_error(&e))?.len();
    most.check_known(length, JString::default)?;
    let mut bytes = Vec::new();
    let read = file.take(most.known + 1).read_to_end(&mut bytes);
    read.map_err(|e| io_error(&e))?;
    most.check_grown(bytes.len())?;
    Ok(bytes)
}

/// `Files.readString(path)`: the text of the file. `OutOfMemoryError` for a
/// file of 2 GiB or more.
pub fn read_string(path: &Path) -> Result<JString, Throwable> {
    Ok(utf8::text(bytes(path, Most::OF_JAVA)?)?.into())
}

/// `Files.readAllBytes(path)`: `OutOfMemoryError` for a file of 2 GiB or
/// more.
pub fn read_all_bytes(path: &Path) -> Result<Array<i8>, Throwable> {
    Ok(Array::of(
        bytes(path, Most::OF_JAVA)?.into_iter().map(|b| b as i8),
    ))
}

/// `Files.readAllLines(path)`: the lines without their ends, in an
/// `ArrayList`.
pub fn read_all_lines(path: &Path) -> Result<List<JString>, Throwable> {
    let (from, lines) = (new_buffered_reader(path)?, ArrayList::new());
    while let Some(line) = from.read_line()? {
        lines.add(line);
    }
    Ok(lines)
}

/// `Files.newBufferedReader(path)`.
pub fn new_buffered_reader(path: &Path) -> Result<BufferedReader, Throwable> {
    Ok(strict_reader(open_to_read(path)?))
}

fn strict_reader(from: InputStream) -> BufferedReader {
    let from = InputStreamReader::made(from, "java.io.InputStreamReader", true);
    BufferedReader::new(from)
}

/// `Files.lines(path)`: the lines, each read when the stream asks for it.
/// The file is open until `close()` or until nothing holds the stream any
/// more. `UncheckedIOException` when a line cannot be read.
pub fn lines(path: &Path) -> Result<Stream<'static, JString>, Throwable> {
    let file = open(path)?;
    let length = file.metadata().map_err(|e| io_error(&e))?.len();
    let name = path.to_jstring();
    if (1..=i32::MAX as u64).contains(&length) {
        // What is added to the file from now on is not read.
        let from = InputStream::of_part(file, length, name);
        let lines = strict_reader(from.clone());
        // The lines that are read already are there also after this.
        return Ok(lines.lines_closing(move || from.close().or_throw()));
    }
    let lines = strict_reader(InputStream::of_file(file, name));
    let reader = lines.clone();
    Ok(lines.lines_closing(move || reader.close().or_throw()))
}

/// Opens a file as the options say: `IllegalArgumentException` for two that
/// do not go together.
fn open_to_write(path: &Path, options: &[StandardOpenOption]) -> Result<fs::File, Throwable> {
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
    let file = disk::open(place(path).as_ref(), &open, has(Create) || has(CreateNew))?;
    file.map_err(|e| failed(path, &e))
}

/// `Files.write(path, bytes, options...)`: `files::write(&path, &bytes,
/// &[])?`, or `&[StandardOpenOption::Append]` for an option.
pub fn write(
    path: &Path,
    bytes: &Array<i8>,
    options: &[StandardOpenOption],
) -> Result<Path, Throwable> {
    let bytes: Vec<u8> = bytes.to_vec().iter().map(|b| *b as u8).collect();
    write_whole(path, &bytes, options)
}

fn write_whole(
    path: &Path,
    bytes: &[u8],
    options: &[StandardOpenOption],
) -> Result<Path, Throwable> {
    let written = open_to_write(path, options)?.write_all(bytes);
    written.map_err(|e| io_error(&e))?;
    Ok(path.clone())
}

/// `Files.writeString(path, text, options...)`, as [`write`].
pub fn write_string(
    path: &Path,
    text: impl Into<JString>,
    options: &[StandardOpenOption],
) -> Result<Path, Throwable> {
    write_whole(path, &utf8::bytes(&text.into().units())?, options)
}

/// `Files.write(path, lines, options...)` for a collection or another
/// `Iterable` of texts, each of which gets a newline.
pub fn write_lines<T: Value>(
    path: &Path,
    lines: impl IntoIterator<Item = T>,
    options: &[StandardOpenOption],
) -> Result<Path, Throwable> {
    let to = new_buffered_writer(path, options)?;
    let written = attempt(|| {
        for line in lines {
            to.append(&line)?;
            to.new_line()?;
        }
        Ok(())
    });
    both(written, to.close())?;
    Ok(path.clone())
}

/// `Files.newBufferedWriter(path, options...)`, as [`write`].
pub fn new_buffered_writer(
    path: &Path,
    options: &[StandardOpenOption],
) -> Result<BufferedWriter, Throwable> {
    let to = FileOutputStream::over(open_to_write(path, options)?);
    let to = OutputStreamWriter::made(to, "java.io.OutputStreamWriter", true);
    Ok(BufferedWriter::new(to))
}

/// `Files.createFile(path)`: `FileAlreadyExistsException` when there is one.
pub fn create_file(path: &Path) -> Result<Path, Throwable> {
    open_to_write(path, &[CreateNew])?;
    Ok(path.clone())
}

/// `Files.createDirectory(path)`: `FileAlreadyExistsException` when there is
/// one.
pub fn create_directory(path: &Path) -> Result<Path, Throwable> {
    match disk::make_folder(place(path).as_ref())? {
        Ok(()) => Ok(path.clone()),
        Err(e) => Err(failed(path, &e)),
    }
}

/// `Files.createDirectories(path)`: the folder and those above it that are
/// not there; one that is there is fine.
pub fn create_directories(path: &Path) -> Result<Path, Throwable> {
    let make = |folder: &Path| {
        Ok::<_, Throwable>(match disk::make_folder(place(folder).as_ref())? {
            Err(e) if e.kind() != ErrorKind::AlreadyExists || !is_directory(folder) => Err(e),
            _ => Ok(()),
        })
    };
    match make(path)? {
        Ok(()) => return Ok(path.clone()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(failed(path, &e)),
        Err(_) => {}
    }
    // From the first folder that is there on.
    let current = std::env::current_dir().map_err(|e| io_error(&e))?;
    let whole = Path::of(current.to_string_lossy().into_owned(), &[])?.resolve_path(path);
    let above = |folder: Path| folder.get_parent().map_or_else(|| Path::of("/", &[]), Ok);
    let mut folder = above(whole.clone())?;
    while let Err(e) = stat(&folder) {
        if !is_missing(&e) {
            return Err(failed(&folder, &e));
        }
        folder = above(folder)?;
    }
    let rest = folder.relativize(&whole)?;
    for i in 0..rest.get_name_count() {
        folder = folder.resolve_path(&rest.get_name(i)?);
        make(&folder)?.map_err(|e| failed(&folder, &e))?;
    }
    Ok(path.clone())
}
