//! `java.util.EnumSet`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::collection::{CollectionOps, Sort};
use super::exceptions::{illegal_argument, illegal_state, no_such_element};
use super::set::{remove_all_of_set, retain_all};
use super::{Collection, Enum, Iterate, Iterator, Object, Set, Throwable, ToCollection};

/// Makes a `Set<T>` in the order of an enum's constants:
/// `EnumSet::none_of()`.
pub struct EnumSet;

impl EnumSet {
    /// `EnumSet.noneOf(Color.class)`.
    pub fn none_of<E: Enum>() -> Set<E> {
        let constants = E::values();
        let words = constants.len().div_ceil(64).max(1);
        Set(Rc::new(Constants {
            constants,
            words: RefCell::new(vec![0; words]),
        }))
    }

    /// `EnumSet.allOf(Color.class)`.
    pub fn all_of<E: Enum>() -> Set<E> {
        EnumSet::of(E::values())
    }

    /// `EnumSet.of(a, b)`.
    pub fn of<E: Enum>(elements: impl IntoIterator<Item = E>) -> Set<E> {
        let set = EnumSet::none_of();
        for x in elements {
            set.add(x);
        }
        set
    }

    /// `EnumSet.range(from, to)`, both included.
    pub fn range<E: Enum>(from: E, to: E) -> Result<Set<E>, Throwable> {
        let (first, last) = (from.ordinal(), to.ordinal());
        if first > last {
            let message = from.to_jstring().concat(" > ").concat(to.to_jstring());
            return Err(illegal_argument(message));
        }
        let mut elements = E::values();
        elements.retain(|x| (first..=last).contains(&x.ordinal()));
        Ok(EnumSet::of(elements))
    }

    /// `EnumSet.copyOf(c)`: `IllegalArgumentException` for an empty
    /// collection that is no `EnumSet`.
    pub fn copy_of<E: Enum>(c: &impl ToCollection<E>) -> Result<Set<E>, Throwable> {
        let c = c.to_collection();
        if c.is_empty() && ![SMALL, LARGE].contains(&c.0.class_name()) {
            return Err(illegal_argument("Collection is empty"));
        }
        let set = EnumSet::none_of();
        set.add_all(&c);
        Ok(set)
    }
}

const SMALL: &str = "java.util.RegularEnumSet";
const LARGE: &str = "java.util.JumboEnumSet";

/// A bit for each constant, in words of 64. An iterator does not look for
/// changes: it goes on with the word as it was when it came to it.
struct Constants<E> {
    constants: Vec<E>,
    words: RefCell<Vec<u64>>,
}

/// The word and the bit of a constant.
fn place(ordinal: usize) -> (usize, u64) {
    (ordinal / 64, 1 << (ordinal % 64))
}

impl<E: Enum> Constants<E> {
    fn has(&self, x: &E) -> bool {
        let (word, bit) = place(x.ordinal() as usize);
        self.words.borrow()[word] & bit != 0
    }

    fn set(&self, ordinal: usize, is_in: bool) {
        let (word, bit) = place(ordinal);
        let mut words = self.words.borrow_mut();
        match is_in {
            true => words[word] |= bit,
            false => words[word] &= !bit,
        }
    }
}

impl<E: Enum> CollectionOps<E> for Constants<E> {
    fn class_name(&self) -> &'static str {
        if self.constants.len() <= 64 {
            SMALL
        } else {
            LARGE
        }
    }

    fn sort_of(&self) -> Sort {
        Sort::Set
    }

    fn size(&self) -> i32 {
        let words = self.words.borrow();
        words.iter().map(|word| word.count_ones() as i32).sum()
    }

    fn iterator(self: Rc<Self>) -> Iterator<E> {
        let left = self.words.borrow()[0];
        Iterator::new(Bits {
            set: self,
            word: Cell::new(0),
            left: Cell::new(left),
            last: Cell::new(None),
        })
    }

    fn contains(self: Rc<Self>, x: &E) -> bool {
        self.has(x)
    }

    fn add(self: Rc<Self>, x: E) -> bool {
        let is_new = !self.has(&x);
        self.set(x.ordinal() as usize, true);
        is_new
    }

    fn add_all(self: Rc<Self>, other: &Collection<E>) -> bool {
        let is_new = |x: &E| self.clone().add(x.clone());
        other.any_order().filter(is_new).count() > 0
    }

    fn remove(self: Rc<Self>, x: &E) -> bool {
        let was_there = self.has(x);
        self.set(x.ordinal() as usize, false);
        was_there
    }

    fn remove_all(self: Rc<Self>, other: &Collection<E>) -> bool {
        remove_all_of_set(&(self as Rc<dyn CollectionOps<E>>), other)
    }

    fn retain_all(self: Rc<Self>, other: &Collection<E>) -> bool {
        retain_all(&(self as Rc<dyn CollectionOps<E>>), other)
    }

    fn clear(self: Rc<Self>) {
        self.words.borrow_mut().fill(0);
    }
}

struct Bits<E> {
    set: Rc<Constants<E>>,
    word: Cell<usize>,
    /// The bits of the word that are still to come.
    left: Cell<u64>,
    last: Cell<Option<usize>>,
}

impl<E: Enum> Iterate<E> for Bits<E> {
    fn has_next(&self) -> bool {
        let words = self.set.words.borrow();
        while self.left.get() == 0 && self.word.get() + 1 < words.len() {
            self.word.set(self.word.get() + 1);
            self.left.set(words[self.word.get()]);
        }
        self.left.get() != 0
    }

    fn next(&self) -> Result<E, Throwable> {
        if !self.has_next() {
            return Err(no_such_element());
        }
        let left = self.left.get();
        let at = self.word.get() * 64 + left.trailing_zeros() as usize;
        self.left.set(left & (left - 1));
        self.last.set(Some(at));
        Ok(self.set.constants[at].clone())
    }

    fn remove(&self) -> Result<(), Throwable> {
        let last = self.last.take().ok_or_else(illegal_state)?;
        self.set.set(last, false);
        Ok(())
    }
}
