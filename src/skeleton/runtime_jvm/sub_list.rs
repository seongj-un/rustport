//! `list.subList(from, to)`.

use std::cell::Cell;
use std::rc::Rc;

use super::array_list::Growing;
use super::collection::{CollectionOps, ListKind, Sort, Test, remove_where};
use super::exceptions::{concurrent_modification, index_out_of_bounds};
use super::list::{Change, ListOps, check_index, check_position, check_range, outside, sort_copy};
use super::list_iterator::{Manner, Walk};
use super::pipeline::Facts;
use super::stream_sources::{ByIndex, ByIterator, OfCollection, Start};
use super::{
    Collection, Comparator, Iterator, List, Object, OrThrow, Throwable, throw, unsupported,
};

/// A part of another list. Once that is changed by other means, nothing
/// can be done with the part.
pub(super) struct Sub<T: Object> {
    root: List<T>,
    /// The part this is a part of.
    parent: Option<Rc<Sub<T>>>,
    /// Where it starts in the root.
    start: i32,
    size: Cell<i32>,
    changes: Cell<u32>,
}

/// A part of a part of a part is let go of one by one, not each inside the
/// other: there may be more of them than the stack has room for.
impl<T: Object> Drop for Sub<T> {
    fn drop(&mut self) {
        let mut parent = self.parent.take();
        while let Some(part) = parent {
            parent = Rc::into_inner(part).and_then(|mut part| part.parent.take());
        }
    }
}

impl<T: Object> Sub<T> {
    /// `root.subList(from, to)`.
    pub(super) fn of(root: List<T>, from: i32, to: i32) -> Result<List<T>, Throwable> {
        check_range(from, to, root.0.length())?;
        Ok(List(Rc::new(Sub {
            parent: None,
            start: from,
            size: Cell::new(to - from),
            changes: Cell::new(root.0.changes()),
            root,
        })))
    }

    fn check(&self) -> Result<(), Throwable> {
        if self.root.0.changes() != self.changes.get() {
            return Err(concurrent_modification());
        }
        Ok(())
    }

    /// After a change through this part, which made it longer by `more`.
    fn changed(&self, more: i32) {
        let mut part = Some(self);
        while let Some(this) = part {
            this.size.set(this.size.get() + more);
            this.changes.set(self.root.0.changes());
            part = this.parent.as_deref();
        }
    }

    /// The first of the places `among` whose element equals `x`, or -1. In
    /// an `ArrayList` the JDK does not look for changes.
    fn find(
        self: Rc<Self>,
        mut among: impl std::iter::Iterator<Item = i32>,
        x: &T,
        back: bool,
    ) -> i32 {
        if self.root_array().is_none() {
            return self.walk(back).find(x);
        }
        let changes = self.root.0.changes();
        let found = among.find(|i| {
            let is = x.equals(&self.get(*i).or_throw());
            if self.root.0.changes() != changes {
                unsupported("an equals that changes the list which asks it");
            }
            is
        });
        found.unwrap_or(-1)
    }

    /// The `ArrayList` it is a part of. It has methods for a range.
    fn root_array(&self) -> Option<Rc<Growing<T>>> {
        self.root.0.clone().array_list()
    }

    /// Where the part is in its root.
    fn range(&self) -> (usize, usize) {
        let start = self.start as usize;
        (start, start + self.size.get() as usize)
    }

    /// The root removes elements, and says whether there were any. When it
    /// throws, the part does not learn of what it did.
    fn removing(
        &self,
        remove: impl FnOnce() -> Result<bool, Throwable>,
    ) -> Result<bool, Throwable> {
        let size = self.root.0.length();
        let removed = remove()?;
        if removed {
            self.changed(self.root.0.length() - size);
        }
        Ok(removed)
    }

    fn remove_found(self: Rc<Self>, other: &Collection<T>, keep: bool) -> bool {
        self.check().or_throw();
        match self.root_array() {
            Some(root) => {
                let (from, to) = self.range();
                self.removing(|| Ok(root.remove_found(from, to, other, keep)))
                    .or_throw()
            }
            None => {
                let mut test = |x: T| Ok(other.contains(&x) != keep);
                remove_where(&self.iterator(), &mut test).or_throw()
            }
        }
    }
}

impl<T: Object> CollectionOps<T> for Sub<T> {
    fn class_name(&self) -> &'static str {
        match self.root_array() {
            Some(_) => "java.util.ArrayList$SubList",
            None => "java.util.AbstractList$SubList",
        }
    }

    fn sort_of(&self) -> Sort {
        Sort::List
    }

    fn as_list(self: Rc<Self>) -> Option<List<T>> {
        Some(self.list())
    }

    fn size(&self) -> i32 {
        self.check().or_throw();
        self.size.get()
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        Iterator::new(self.walk(false))
    }

    fn source(self: Rc<Self>) -> Start<T> {
        let Some(root) = self.root_array() else {
            return match self.root.0.manner() {
                Manner::Array => (Box::new(ByIndex::new(self.list())), Facts::default()),
                _ => (
                    Box::new(ByIterator::new(OfCollection(self))),
                    Facts::default(),
                ),
            };
        };
        self.check().or_throw();
        Growing::source_of(root, move || {
            let (from, to) = self.range();
            (from, to, self.changes.get())
        })
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.index_of(x) >= 0
    }

    fn add(self: Rc<Self>, x: T) -> bool {
        self.insert(self.size(), x).or_throw();
        true
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.insert_all(self.size.get(), other).or_throw()
    }

    fn remove_if(self: Rc<Self>, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        self.check()?;
        match self.root_array() {
            Some(root) => {
                let (from, to) = self.range();
                self.removing(|| root.remove_where(from, to, test))
            }
            None => remove_where(&self.iterator(), test),
        }
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.remove_found(other, false)
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.remove_found(other, true)
    }

    fn clear(self: Rc<Self>) {
        self.remove_range(0, self.size());
    }
}

impl<T: Object> ListOps<T> for Sub<T> {
    fn list(self: Rc<Self>) -> List<T> {
        List(self)
    }

    fn get(&self, index: i32) -> Result<T, Throwable> {
        check_index(index, self.size.get())?;
        self.check()?;
        match self.root_array() {
            Some(root) => root.place((self.start + index) as usize),
            None => self.root.0.get(self.start + index),
        }
    }

    fn set(&self, index: i32, x: T) -> Result<T, Throwable> {
        check_index(index, self.size.get())?;
        self.check()?;
        self.root.0.set(self.start + index, x)
    }

    fn insert(&self, index: i32, x: T) -> Result<(), Throwable> {
        check_position(index, self.size.get())?;
        self.check()?;
        self.root.0.insert(self.start + index, x)?;
        self.changed(1);
        Ok(())
    }

    fn insert_all(&self, index: i32, other: &Collection<T>) -> Result<bool, Throwable> {
        check_position(index, self.size.get())?;
        let more = other.size();
        if more == 0 {
            return Ok(false);
        }
        self.check()?;
        self.root.0.insert_all(self.start + index, other)?;
        self.changed(more);
        Ok(true)
    }

    fn take(&self, index: i32) -> Result<T, Throwable> {
        check_index(index, self.size.get())?;
        self.check()?;
        let x = self.root.0.take(self.start + index)?;
        self.changed(-1);
        Ok(x)
    }

    fn remove_range(&self, from: i32, to: i32) {
        self.check().or_throw();
        self.root.0.remove_range(self.start + from, self.start + to);
        self.changed(from - to);
    }

    fn sort(self: Rc<Self>, by: Option<&Comparator<T>>) {
        self.check().or_throw();
        match self.root_array() {
            Some(root) => {
                let (from, to) = self.range();
                root.sort_where(from, to, by);
            }
            None => sort_copy(&self.list(), by),
        }
    }

    fn replace_all(self: Rc<Self>, change: &mut Change<'_, T>) -> Result<(), Throwable> {
        match self.root_array() {
            // It does not look for other changes.
            Some(root) => {
                let (from, to) = self.range();
                root.replace_where(from, to, change)
            }
            None => self.walk(false).replace_all(change),
        }
    }

    fn sub_list(self: Rc<Self>, from: i32, to: i32) -> Result<List<T>, Throwable> {
        check_range(from, to, self.size.get())?;
        let changes = match self.root_array() {
            Some(_) => self.changes.get(),
            None => self.root.0.changes(),
        };
        Ok(List(Rc::new(Sub {
            root: self.root.clone(),
            start: self.start + from,
            size: Cell::new(to - from),
            changes: Cell::new(changes),
            parent: Some(self),
        })))
    }

    fn walk(self: Rc<Self>, back: bool) -> Walk<T> {
        self.check().or_throw();
        let root = &self.root.0;
        let at = self.start + if back { self.size.get() } else { 0 };
        if at > root.length() && self.root_array().is_none() {
            // The root has become shorter than the part.
            let e = match root.manner() {
                Manner::Linked => outside(at, root.length()),
                _ => index_out_of_bounds(&format!("Index: {at}")),
            };
            throw(e);
        }
        Walk::new(self.list(), back)
    }

    fn length(&self) -> i32 {
        self.size.get()
    }

    fn changes(&self) -> u32 {
        self.root.0.changes()
    }

    fn kind(&self) -> ListKind {
        match self.root_array() {
            Some(_) => ListKind::PartOfArray,
            None => ListKind::Plain,
        }
    }

    fn index_of(self: Rc<Self>, x: &T) -> i32 {
        let end = self.size();
        self.find(0..end, x, false)
    }

    fn last_index_of(self: Rc<Self>, x: &T) -> i32 {
        let end = self.size();
        self.find((0..end).rev(), x, true)
    }

    fn manner(&self) -> Manner {
        match self.root_array() {
            Some(_) => Manner::Array,
            None => Manner::Part(self.root.0.manner() == Manner::Linked),
        }
    }
}
