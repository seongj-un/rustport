//! The map of `Collectors.partitioningBy`, which has both keys at all times
//! and cannot be changed.

use std::rc::Rc;

use super::entry::{Pair, SetValue};
use super::exceptions::unsupported_operation;
use super::fixed_list::Fixed;
use super::fixed_set::fixed_iterator;
use super::map::{Each, MapOps, View};
use super::{Entry, Iterator, Map, Object, Throwable, objects};

struct Partition<V>([Rc<Pair<bool, V>>; 2]);

pub(super) fn partition<V: Object>(for_true: V, for_false: V) -> Map<bool, V> {
    let pairs = [Pair::new(false, for_false), Pair::new(true, for_true)];
    Map(Rc::new(Partition(pairs)))
}

impl<V: Object> MapOps<bool, V> for Partition<V> {
    fn class_name(&self) -> &'static str {
        "java.util.stream.Collectors$Partition"
    }

    fn view_class(&self, view: View) -> &'static str {
        match view {
            View::Keys => "java.util.AbstractMap$1",
            View::Values => "java.util.AbstractMap$2",
            View::Entries => "java.util.stream.Collectors$Partition$1",
        }
    }

    fn size(&self) -> i32 {
        2
    }

    fn find(&self, key: &bool) -> Option<Rc<Pair<bool, V>>> {
        Some(self.0[usize::from(*key)].clone())
    }

    fn walk(self: Rc<Self>) -> Iterator<Rc<Pair<bool, V>>> {
        fixed_iterator(self.0.to_vec(), Fixed::Single)
    }

    /// Looks at the value for `true` first, which comes last in a walk.
    fn contains_value(self: Rc<Self>, value: &V) -> bool {
        let [for_false, for_true] = &self.0;
        objects::equals(value, &for_true.value()) || objects::equals(value, &for_false.value())
    }

    /// Here the value of the entry is asked.
    fn contains_entry(&self, entry: &Entry<bool, V>) -> bool {
        let mut pairs = self.0.iter().cloned();
        pairs.any(|pair| entry.equals(&Entry::over(pair, SetValue::Throws)))
    }

    fn put(&self, _key: bool, _value: V) -> Option<V> {
        unsupported_operation()
    }

    fn remove(&self, _key: &bool) -> Option<V> {
        unsupported_operation()
    }

    /// The function is called, and then the first entry refuses the value.
    fn replace_all(self: Rc<Self>, change: &mut Each<'_, bool, V>) -> Result<(), Throwable> {
        let first = &self.0[0];
        change(Pair::new(first.key(), first.value()))?;
        unsupported_operation()
    }

    fn set_value(&self) -> SetValue {
        SetValue::ThrowsAnew
    }
}
