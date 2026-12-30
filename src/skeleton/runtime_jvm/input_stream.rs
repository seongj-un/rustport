//! `java.io.InputStream`: `System.in` and the files that are read.

use std::cell::RefCell;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::rc::Rc;

use super::exceptions::{io_error, out_of_memory, stream_closed};
use super::object::identity_object;
use super::{Array, JString, Throwable};

/// A Java `InputStream`: `System.in` or a `FileInputStream`. Copies are the
/// same one, and take turns.
///
/// `System.in` reads 8192 bytes ahead, as in the JDK, and gives those to
/// whoever asks first: a second `Scanner` of it does not see what the first
/// has read.
#[derive(Clone)]
pub struct InputStream(Rc<RefCell<State>>);

struct State {
    /// The name a `FileInputStream` was opened with. That one does not read
    /// ahead.
    file: Option<JString>,
    /// Once the stream is closed, what a read gives then.
    from: Result<Box<dyn Supply>, Closed>,
    /// What was read ahead, and how much of it is given already.
    ahead: Vec<u8>,
    given: usize,
    /// All of it was asked for once.
    all: bool,
}

const AHEAD: usize = 8192;

type Closed = fn() -> Result<usize, Throwable>;

/// Where the bytes come from.
trait Supply: Read {
    /// What a read gives after the stream is closed.
    fn closed(&self) -> Closed {
        || Err(stream_closed())
    }

    /// Whether there may be more without waiting, after a read.
    fn more(&self) -> bool;

    /// How many bytes a file has, and how many of them are read.
    fn length_and_place(&mut self) -> Option<(u64, u64)> {
        None
    }
}

/// How many bytes `readAllBytes` gives. An array has no more than
/// `Integer.MAX_VALUE` elements. The JDK makes one that long for a file
/// whose length the system says, and one that is 8 shorter of bytes it
/// counts as they come.
#[derive(Debug, Clone, Copy)]
pub(super) struct Most {
    pub(super) known: u64,
    pub(super) counted: u64,
}

impl Most {
    pub(super) const OF_JAVA: Most = Most {
        known: i32::MAX as u64,
        counted: i32::MAX as u64 - 8,
    };

    /// `OutOfMemoryError` for a file that is too long, before it is read.
    /// `what` is said behind the reason.
    pub(super) fn check_known(
        self,
        length: u64,
        what: impl FnOnce() -> JString,
    ) -> Result<(), Throwable> {
        if length <= self.known {
            return Ok(());
        }
        let message = JString::new("Required array size too large");
        Err(out_of_memory(message.concat(what())))
    }

    /// The same for the bytes that came so far.
    pub(super) fn check_counted(self, bytes: usize) -> Result<(), Throwable> {
        match bytes as u64 <= self.counted {
            true => Ok(()),
            false => Err(out_of_memory("Required array size too large")),
        }
    }

    /// The same for a file that turned out longer than the system said.
    pub(super) fn check_grown(self, bytes: usize) -> Result<(), Throwable> {
        let most = self.known;
        match bytes as u64 <= most {
            true => Ok(()),
            false => Err(out_of_memory(format!(
                "Required array length {most} + 1 is too large"
            ))),
        }
    }
}

/// A file: a read that gave less than it was asked for was the last one.
struct Ready<R> {
    from: R,
    short: bool,
}

impl<R: Read> Read for Ready<R> {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let n = self.from.read(to)?;
        self.short = n < to.len();
        Ok(n)
    }
}

impl<R: Read> Supply for Ready<R> {
    fn more(&self) -> bool {
        !self.short
    }
}

/// The file of a `FileInputStream`.
struct Opened(Ready<File>);

impl Read for Opened {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(to)
    }
}

impl Supply for Opened {
    fn closed(&self) -> Closed {
        || Err(Throwable::new("java.io.IOException", "Stream Closed"))
    }

    fn more(&self) -> bool {
        self.0.more()
    }

    fn length_and_place(&mut self) -> Option<(u64, u64)> {
        let what = self.0.from.metadata().ok()?;
        let place = self.0.from.stream_position();
        what.is_file().then_some((what.len(), place.ok()?))
    }
}

/// The first bytes of a file, as `Files.lines` reads them: no more than were
/// there when it was opened, and it never says that there are more. Where
/// the file ends before that, this ends for good.
///
/// It says itself where it reads: `/dev/stdin` on macOS has one place with
/// all that read standard input, and a pipe has none.
struct Part {
    file: File,
    at: u64,
    end: u64,
}

impl Read for Part {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let left = usize::try_from(self.end - self.at).unwrap_or(usize::MAX);
        let most = left.min(to.len());
        if most == 0 {
            return Ok(0);
        }
        let n = self.file.read_at(&mut to[..most], self.at)?;
        self.at += n as u64;
        if n == 0 {
            self.end = self.at;
        }
        Ok(n)
    }
}

impl Supply for Part {
    fn closed(&self) -> Closed {
        match self.at == self.end {
            // The JDK does not ask the file any more.
            true => || Ok(0),
            false => || {
                let class = "java.nio.channels.ClosedChannelException";
                Err(Throwable::without_message(class))
            },
        }
    }

    fn more(&self) -> bool {
        false
    }
}

/// A pipe or a terminal. A read that filled its room says nothing of what
/// is left, and one more could wait for it, so this asks for more than
/// there can be at a time and hands that out.
struct Waited<R> {
    from: R,
    room: Vec<u8>,
    /// What of the room is read, and how much of that is given already.
    end: usize,
    given: usize,
}

/// More than a pipe holds, which is 65536 bytes. A pipe that was made
/// larger, or a socket, may give exactly this much at once with nothing
/// behind it. Then this waits for the next byte before the program sees
/// what came, where the JDK goes on; the system tells how much is left only
/// by a call the standard library does not have.
const ROOM: usize = 2 * 65536;

impl<R: Read> Read for Waited<R> {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.given == self.end {
            self.room.resize(ROOM, 0);
            (self.end, self.given) = (self.from.read(&mut self.room)?, 0);
        }
        let n = to.len().min(self.end - self.given);
        to[..n].copy_from_slice(&self.room[self.given..][..n]);
        self.given += n;
        Ok(n)
    }
}

impl<R: Read> Supply for Waited<R> {
    fn more(&self) -> bool {
        self.given < self.end || self.end == ROOM
    }
}

impl State {
    fn is_empty(&self) -> bool {
        self.given == self.ahead.len()
    }

    /// Reads into `to` what one call gives, 0 at the end.
    fn read(&mut self, to: &mut [u8]) -> Result<usize, Throwable> {
        let from = match &mut self.from {
            Ok(from) => from,
            Err(closed) => return closed(),
        };
        loop {
            match from.read(to) {
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(io_error(&e)),
            }
        }
    }

    /// Reads ahead; nothing at the end.
    fn fill(&mut self) -> Result<(), Throwable> {
        let mut ahead = std::mem::take(&mut self.ahead);
        ahead.resize(AHEAD, 0);
        let n = self.read(&mut ahead);
        ahead.truncate(*n.as_ref().unwrap_or(&0));
        (self.ahead, self.given) = (ahead, 0);
        n.map(|_| ())
    }

    fn more(&self) -> bool {
        let from = self.from.as_ref();
        from.is_ok_and(|from| !self.is_empty() || from.more())
    }
}

impl InputStream {
    /// `System.in`.
    pub(super) fn system() -> InputStream {
        let from = std::io::stdin();
        let file = from.as_fd().try_clone_to_owned().map(File::from);
        match file.and_then(|file| file.metadata()) {
            Ok(what) if what.is_file() => InputStream::over(from),
            _ => InputStream::waited(from),
        }
    }

    /// As `System.in` when that is a file.
    pub(super) fn over(from: impl Read + 'static) -> InputStream {
        InputStream::made(Ready { from, short: false }, None)
    }

    /// As `System.in` when that is a pipe or a terminal.
    pub(super) fn waited(from: impl Read + 'static) -> InputStream {
        let from = Waited {
            from,
            room: Vec::new(),
            end: 0,
            given: 0,
        };
        InputStream::made(from, None)
    }

    /// The file `name`, which is open.
    pub(super) fn of_file(file: File, name: JString) -> InputStream {
        let from = Ready {
            from: file,
            short: false,
        };
        InputStream::made(Opened(from), Some(name))
    }

    /// The first `length` bytes of a file, for `Files.lines`.
    pub(super) fn of_part(file: File, length: u64, name: JString) -> InputStream {
        let (at, end) = (0, length);
        InputStream::made(Part { file, at, end }, Some(name))
    }

    fn made(from: impl Supply + 'static, file: Option<JString>) -> InputStream {
        InputStream(Rc::new(RefCell::new(State {
            file,
            from: Ok(Box::new(from)),
            ahead: Vec::new(),
            given: 0,
            all: false,
        })))
    }

    /// `s == other`: the same stream.
    pub fn same(&self, other: &InputStream) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// `s.read()`: the next byte, 0 to 255, or -1 at the end.
    pub fn read(&self) -> Result<i32, Throwable> {
        let mut byte = [0];
        Ok(match self.fetch(&mut byte)? {
            0 => -1,
            _ => byte[0].into(),
        })
    }

    /// `s.read(bytes)`: how many bytes it put at the start of the array, or
    /// -1 at the end.
    pub fn read_into(&self, bytes: &Array<i8>) -> Result<i32, Throwable> {
        let (mut to, mut n) = (vec![0; bytes.length() as usize], 0);
        let read = self.fetch_until(&mut to, &mut n);
        bytes.with(|bytes| {
            for (byte, new) in bytes.iter_mut().zip(&to[..n]) {
                *byte = *new as i8;
            }
        });
        read?;
        Ok(if n == 0 && !to.is_empty() {
            -1
        } else {
            n as i32
        })
    }

    /// `s.readAllBytes()`: the rest. `OutOfMemoryError` when that is more
    /// than an array holds.
    pub fn read_all_bytes(&self) -> Result<Array<i8>, Throwable> {
        self.rest(Most::OF_JAVA)
    }

    pub(super) fn rest(&self, most: Most) -> Result<Array<i8>, Throwable> {
        let is_known = {
            let state = &mut *self.0.borrow_mut();
            if state.file.is_some() && state.from.is_err() && !state.all {
                // The JDK first asks the system how long the file is.
                return Err(Throwable::new("java.io.IOException", "Bad file descriptor"));
            }
            state.all = true;
            let from = state.from.as_mut().ok();
            let file = from.and_then(|from| from.length_and_place());
            match (&state.file, file) {
                (Some(name), Some((length, at))) if length > at => {
                    let left = length - at;
                    let sizes = format!(": {left} = {length} - {at}");
                    let what = || JString::new(" for ").concat(name).concat(sizes);
                    most.check_known(left, what)?;
                    true
                }
                _ => false,
            }
        };
        let (mut all, mut part) = (Vec::new(), vec![0; AHEAD]);
        loop {
            match self.fetch(&mut part)? {
                0 => return Ok(all.into()),
                n => all.extend(part[..n].iter().map(|b| *b as i8)),
            }
            match is_known {
                true => most.check_grown(all.len())?,
                false => most.check_counted(all.len())?,
            }
        }
    }

    /// `s.close()`. A `Scanner` or a reader that is closed closes it too.
    pub fn close(&self) -> Result<(), Throwable> {
        let state = &mut *self.0.borrow_mut();
        if let Ok(from) = &state.from {
            state.from = Err(from.closed());
        }
        state.ahead.clear();
        state.given = 0;
        Ok(())
    }

    /// Fills `to` as far as that takes no waiting once there is something:
    /// how many bytes it has, 0 at the end.
    pub(super) fn fetch(&self, to: &mut [u8]) -> Result<usize, Throwable> {
        let mut n = 0;
        self.fetch_until(to, &mut n)?;
        Ok(n)
    }

    /// The same, with how many bytes it has by the time the reading fails.
    fn fetch_until(&self, to: &mut [u8], n: &mut usize) -> Result<(), Throwable> {
        let state = &mut *self.0.borrow_mut();
        if state.file.is_some() && state.is_empty() {
            if !to.is_empty() {
                *n = state.read(to)?;
            }
            return Ok(());
        }
        if state.from.is_err() {
            return Err(stream_closed());
        }
        while *n < to.len() {
            let rest = &mut to[*n..];
            let got = if state.is_empty() && rest.len() >= AHEAD {
                state.read(rest)?
            } else {
                if state.is_empty() {
                    state.fill()?;
                }
                let ahead = &state.ahead[state.given..];
                let got = ahead.len().min(rest.len());
                rest[..got].copy_from_slice(&ahead[..got]);
                state.given += got;
                got
            };
            *n += got;
            if got == 0 || !state.more() {
                break;
            }
        }
        Ok(())
    }

    /// Whether there may be more without waiting.
    pub(super) fn more(&self) -> bool {
        self.0.borrow().more()
    }

    /// Whether there is more, which it waits for.
    pub(super) fn wait(&self) -> bool {
        let state = &mut *self.0.borrow_mut();
        if state.is_empty() {
            _ = state.fill();
        }
        !state.is_empty()
    }
}

identity_object!(InputStream, |s: &InputStream| match s.0.borrow().file {
    Some(_) => "java.io.FileInputStream",
    None => "java.io.BufferedInputStream",
});
