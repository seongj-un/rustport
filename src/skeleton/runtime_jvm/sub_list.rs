//! The views `subList` and `reversed` give.

use std::rc::Rc;

use super::collection::CollectionOps;
use super::list::{Change, ListOps};
use super::{Comparator, Iterator, List, Object, Throwable};

pub(super) struct Reversed<T: Object>(pub(super) List<T>);

impl<T: Object> CollectionOps<T> for Reversed<T> {
    fn class_name(&self) -> &'static str {
        todo!()
    }

    fn size(&self) -> i32 {
        todo!()
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        todo!()
    }
}

impl<T: Object> ListOps<T> for Reversed<T> {
    fn get(&self, _index: i32) -> Result<T, Throwable> {
        todo!()
    }

    fn sort(self: Rc<Self>, _by: Option<&Comparator<T>>) {
        todo!()
    }

    fn replace_all(self: Rc<Self>, _change: &mut Change<'_, T>) -> Result<(), Throwable> {
        todo!()
    }

    fn sub_list(self: Rc<Self>, _from: i32, _to: i32) -> Result<List<T>, Throwable> {
        todo!()
    }

    fn changes(&self) -> u32 {
        todo!()
    }
}
