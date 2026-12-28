//! `java.util.Set`.

use std::rc::Rc;

use super::collection::{CollectionOps, collection_handle};
use super::{Object, ToCollection};

/// A `Set<T>`, whatever made it: `HashSet::new()`, `LinkedHashSet::new()`,
/// `EnumSet::none_of()`, [`Set::of`], the keys of a map, or a
/// [`TreeSet`](super::TreeSet) with `.into()`. Copies are the same set.
///
/// A walk is in the JDK's order. Where that changes from run to run
/// ([`Set::of`] with two or more elements, a `HashSet` of enums or of
/// objects without a `hashCode`) it stops the program.
pub struct Set<T: Object>(pub(super) Rc<dyn CollectionOps<T>>);

collection_handle!(Set);

impl<T: Object> Set<T> {
    /// `Set.of(a, b)`: it cannot be changed and holds no `null`;
    /// `IllegalArgumentException: duplicate element: a`, thrown.
    pub fn of(elements: impl IntoIterator<Item = T>) -> Set<T> {
        super::fixed_map::set_of(elements.into_iter().collect())
    }

    /// `Set.copyOf(c)`: it cannot be changed and holds no `null`.
    pub fn copy_of(c: &impl ToCollection<T>) -> Set<T> {
        super::fixed_map::set_copy_of(&c.to_collection())
    }
}
