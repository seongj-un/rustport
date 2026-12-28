//! Lists that cannot be changed, or only in part: `List.of`, those of
//! `Collections`, and `Arrays.asList`.

use super::{Collection, List, Object};

/// `List.of(elements)`.
pub(super) fn of<T: Object>(_elements: Vec<T>) -> List<T> {
    todo!()
}

/// `List.copyOf(c)`.
pub(super) fn copy_of<T: Object>(_c: &Collection<T>) -> List<T> {
    todo!()
}
