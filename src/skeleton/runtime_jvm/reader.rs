//! `java.io.Reader`.

use std::rc::Rc;

use super::object::identity_object;
use super::{Array, Throwable};

/// A Java `Reader`: an `InputStreamReader`, a `StringReader` or a
/// `BufferedReader`. Copies are the same one, and take turns.
#[derive(Clone)]
pub struct Reader(pub(super) Rc<dyn Source>);

/// What a [`Reader`] gives.
pub(super) trait Source {
    fn class_name(&self) -> &'static str;

    /// Adds to `to` between 1 and `most` units, none at the end, and waits
    /// only for the first.
    fn fetch(&self, to: &mut Vec<u16>, most: usize) -> Result<(), Throwable>;

    /// `read()`: the next unit, `None` at the end.
    fn next(&self) -> Result<Option<u16>, Throwable> {
        let mut unit = Vec::new();
        self.fetch(&mut unit, 1)?;
        Ok(unit.first().copied())
    }

    /// Whether there may be more without waiting.
    fn more(&self) -> bool;

    fn ready(&self) -> Result<bool, Throwable>;

    fn close(&self) -> Result<(), Throwable>;
}

impl Reader {
    /// `r == other`: the same reader.
    pub fn same(&self, other: &Reader) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }

    /// `r.read()`: the next `char`, or -1 at the end. `(char) r.read()` is
    /// `r.read()? as u16`.
    pub fn read(&self) -> Result<i32, Throwable> {
        Ok(self.0.next()?.map_or(-1, i32::from))
    }

    /// `r.read(chars)`: how many it put at the start of the array, or -1 at
    /// the end.
    pub fn read_into(&self, chars: &Array<u16>) -> Result<i32, Throwable> {
        let (mut units, most) = (Vec::new(), chars.length() as usize);
        let read = self.0.fetch(&mut units, most);
        // Also what came before the reading failed.
        chars.with(|chars| chars[..units.len()].copy_from_slice(&units));
        read?;
        Ok(if units.is_empty() && most > 0 {
            -1
        } else {
            units.len() as i32
        })
    }

    /// `r.ready()`: whether there is more to read. When nothing has come
    /// yet it waits, where the JDK says `false`; for a file that is the end.
    pub fn ready(&self) -> Result<bool, Throwable> {
        self.0.ready()
    }

    /// `r.close()`, which closes what it reads from too.
    pub fn close(&self) -> Result<(), Throwable> {
        self.0.close()
    }
}

identity_object!(Reader, |r: &Reader| r.0.class_name());
