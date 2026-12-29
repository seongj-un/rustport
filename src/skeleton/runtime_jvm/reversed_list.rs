//! `list.reversed()`.

use std::rc::Rc;

use super::collection::{CollectionOps, Sort, Test, remove_one, remove_where};
use super::exceptions::{index_out_of_bounds, unsupported_operation};
use super::list::{Change, ListOps, check_index, check_position};
use super::list_iterator::Walk;
use super::{Collection, Comparator, Iterator, List, Object, OrThrow, Throwable};

/// A list from its end to its start.
pub(super) struct Reversed<T: Object>(List<T>);

impl<T: Object> Reversed<T> {
    pub(super) fn of(list: List<T>) -> List<T> {
        List(Rc::new(Reversed(list)))
    }

    /// The list, to change it.
    fn to_change(&self) -> &List<T> {
        if self.0.0.refuses_changes() {
            unsupported_operation();
        }
        &self.0
    }
}

impl<T: Object> CollectionOps<T> for Reversed<T> {
    fn class_name(&self) -> &'static str {
        "java.util.ReverseOrderListView"
    }

    fn sort_of(&self) -> Sort {
        Sort::List
    }

    fn as_list(self: Rc<Self>) -> Option<List<T>> {
        Some(self.list())
    }

    fn size(&self) -> i32 {
        self.0.size()
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        Iterator::new(self.walk(false))
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        let mut elements = self.0.0.clone().to_vec();
        elements.reverse();
        elements
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.0.contains(x)
    }

    fn add(self: Rc<Self>, x: T) -> bool {
        self.to_change().add_at(0, x).or_throw();
        true
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        // Without elements it does not look at the list.
        let list = self.to_change();
        let mut added = other.0.clone().to_vec();
        added.reverse();
        let added = super::arrays::as_list(&added.into());
        !added.is_empty() && list.add_all_at(0, &added).or_throw()
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        self.to_change();
        remove_one(&self.iterator(), x)
    }

    fn remove_if(self: Rc<Self>, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        self.to_change().0.clone().remove_if(test)
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.to_change();
        remove_where(&self.iterator(), &mut |x| Ok(other.contains(&x))).or_throw()
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.to_change();
        remove_where(&self.iterator(), &mut |x| Ok(!other.contains(&x))).or_throw()
    }

    fn clear(self: Rc<Self>) {
        self.to_change().clear();
    }
}

impl<T: Object> ListOps<T> for Reversed<T> {
    fn list(self: Rc<Self>) -> List<T> {
        List(self)
    }

    fn get(&self, index: i32) -> Result<T, Throwable> {
        let size = self.0.size();
        check_index(index, size)?;
        self.0.get(size - index - 1)
    }

    fn set(&self, index: i32, x: T) -> Result<T, Throwable> {
        self.to_change();
        let size = self.0.size();
        check_index(index, size)?;
        self.0.set(size - index - 1, x)
    }

    fn insert(&self, index: i32, x: T) -> Result<(), Throwable> {
        self.to_change();
        let size = self.0.size();
        check_position(index, size)?;
        self.0.add_at(size - index, x)
    }

    fn insert_all(&self, index: i32, other: &Collection<T>) -> Result<bool, Throwable> {
        self.to_change();
        let size = self.0.size();
        check_position(index, size)?;
        let mut added = other.0.clone().to_vec();
        if added.is_empty() {
            return Ok(false);
        }
        added.reverse();
        let added = super::arrays::as_list(&added.into());
        self.0.add_all_at(size - index, &added)
    }

    fn take(&self, index: i32) -> Result<T, Throwable> {
        self.to_change();
        let size = self.0.size();
        check_index(index, size)?;
        self.0.remove_at(size - index - 1)
    }

    fn index_of(self: Rc<Self>, x: &T) -> i32 {
        match self.0.last_index_of(x) {
            -1 => -1,
            i => self.0.size() - i - 1,
        }
    }

    fn last_index_of(self: Rc<Self>, x: &T) -> i32 {
        match self.0.index_of(x) {
            -1 => -1,
            i => self.0.size() - i - 1,
        }
    }

    fn sort(self: Rc<Self>, by: Option<&Comparator<T>>) {
        self.to_change().sort(&match by {
            Some(by) => by.reversed(),
            None => Comparator::reverse_order(),
        });
    }

    fn replace_all(self: Rc<Self>, change: &mut Change<'_, T>) -> Result<(), Throwable> {
        self.to_change().0.clone().replace_all(change)
    }

    fn sub_list(self: Rc<Self>, from: i32, to: i32) -> Result<List<T>, Throwable> {
        let size = self.0.size();
        if from < 0 || from > to || to > size {
            let message = format!("Range [{from}, {to}) out of bounds for length {size}");
            return Err(index_out_of_bounds(&message));
        }
        Ok(self.0.sub_list(size - to, size - from)?.reversed())
    }

    fn reversed(self: Rc<Self>) -> List<T> {
        self.0.clone()
    }

    fn walk(self: Rc<Self>, back: bool) -> Walk<T> {
        self.0.0.clone().walk(!back)
    }
}
