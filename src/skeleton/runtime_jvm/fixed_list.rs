//! Lists that cannot be changed, or not in size.

use std::rc::Rc;

use super::array::bad_index;
use super::collection::{Action, CollectionOps, ListKind, Sort, Test, add_none};
use super::exceptions::{
    illegal_state, index_out_of_bounds, no_such_element, null_pointer, unsupported_operation,
};
use super::iterator::Iterate;
use super::list::{Change, ListOps, check_range, no_element, outside};
use super::list_iterator::{Manner, Walk};
use super::object::same_or_equal;
use super::pipeline::Facts;
use super::stream_sources::{ByIterator, OfCollection, Start};
use super::{
    Array, Collection, Comparator, Iterator, List, Object, Throwable, ToCollection, sorting,
};

/// Which method made a list that cannot be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fixed {
    /// `List.of` and `List.copyOf`, which take no `null`.
    Of,
    /// A sublist of one.
    PartOf,
    /// `Stream.toList`, which may hold `null`.
    Streamed,
    /// A sublist of one.
    PartOfStreamed,
    /// `Collections.emptyList`.
    Empty,
    /// `Collections.singletonList`.
    Single,
    /// `Collections.nCopies`.
    Copies,
}

struct FixedList<T> {
    made_by: Fixed,
    elements: Vec<T>,
}

pub(super) fn fixed<T: Object>(made_by: Fixed, elements: Vec<T>) -> List<T> {
    List(Rc::new(FixedList { made_by, elements }))
}

/// `List.of(elements)`.
pub(super) fn of<T: Object>(elements: Vec<T>) -> List<T> {
    if elements.iter().any(Object::is_null) {
        null_pointer();
    }
    fixed(Fixed::Of, elements)
}

/// `List.copyOf(c)`.
pub(super) fn copy_of<T: Object>(c: &Collection<T>) -> List<T> {
    match c.0.clone().list_of() {
        Some(list) => list,
        None if c.is_empty() => of(Vec::new()),
        None => of(c.0.clone().to_vec()),
    }
}

impl<T: Object> FixedList<T> {
    /// Whether it was made by `List.of` or a stream, whose lists throw
    /// `UnsupportedOperationException` also where there is nothing to do.
    fn strict(&self) -> bool {
        !matches!(self.made_by, Fixed::Empty | Fixed::Single | Fixed::Copies)
    }

    /// The first or the last element that `x` equals. Copies of one object
    /// are asked once.
    fn place(&self, x: &T, last: bool) -> i32 {
        let n = self.elements.len();
        let mut places = 0..match self.made_by {
            Fixed::Copies => n.min(1),
            _ => n,
        };
        let is_there = |i: &usize| self.is_it(x, &self.elements[*i]);
        let at = match last {
            false => places.find(is_there),
            true => places.rfind(is_there),
        };
        match at {
            None => -1,
            Some(_) if last && self.made_by == Fixed::Copies => n as i32 - 1,
            Some(i) => i as i32,
        }
    }

    /// Whether `x` equals `y`, an element. All but the smallest lists of
    /// `List.of` do not ask an object that is `y` itself.
    fn is_it(&self, x: &T, y: &T) -> bool {
        let asks = match self.made_by {
            Fixed::Of => self.elements.len() < 3,
            _ => !self.strict(),
        };
        match asks {
            true => x.equals(y),
            false => same_or_equal(x, y),
        }
    }

    fn null_free(&self, x: &T) {
        if matches!(self.made_by, Fixed::Of | Fixed::PartOf) && x.is_null() {
            null_pointer();
        }
    }
}

impl<T: Object> CollectionOps<T> for FixedList<T> {
    fn class_name(&self) -> &'static str {
        match self.made_by {
            Fixed::Of if (1..=2).contains(&self.elements.len()) => {
                "java.util.ImmutableCollections$List12"
            }
            Fixed::Of | Fixed::Streamed => "java.util.ImmutableCollections$ListN",
            Fixed::PartOf | Fixed::PartOfStreamed => "java.util.ImmutableCollections$SubList",
            Fixed::Empty => "java.util.Collections$EmptyList",
            Fixed::Single => "java.util.Collections$SingletonList",
            Fixed::Copies => "java.util.Collections$CopiesList",
        }
    }

    fn is_empty_one(&self) -> bool {
        self.made_by == Fixed::Empty
    }

    fn sort_of(&self) -> Sort {
        Sort::List
    }

    fn as_list(self: Rc<Self>) -> Option<List<T>> {
        Some(self.list())
    }

    fn shared(&self) -> Option<&'static str> {
        let maker = match self.made_by {
            Fixed::Of => "List.of",
            Fixed::Streamed => "Stream.toList",
            Fixed::Empty => "Collections.emptyList",
            _ => return None,
        };
        self.elements.is_empty().then_some(maker)
    }

    fn list_of(self: Rc<Self>) -> Option<List<T>> {
        (self.made_by == Fixed::Of).then(|| self.list())
    }

    fn size(&self) -> i32 {
        self.elements.len() as i32
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        let fixed = self.strict() || self.made_by == Fixed::Single;
        let plain = self.made_by != Fixed::Copies;
        let walk = self.walk(false);
        match plain {
            true => Iterator::new(Places { walk, fixed }),
            false => Iterator::new(walk),
        }
    }

    fn source(self: Rc<Self>) -> Start<T> {
        // The JDK knows that of the lists with one element.
        let is_one = self.made_by == Fixed::Of && self.elements.len() == 1;
        let facts = Facts {
            distinct: is_one || self.made_by == Fixed::Single,
            ..Facts::default()
        };
        (Box::new(ByIterator::new(OfCollection(self))), facts)
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        self.elements.clone()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.index_of(x) >= 0
    }

    fn add_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        if self.strict() {
            unsupported_operation();
        }
        add_none(other)
    }

    fn remove(self: Rc<Self>, x: &T) -> bool {
        if self.strict() {
            unsupported_operation();
        }
        super::collection::remove_one(&self.iterator(), x)
    }

    fn remove_if(self: Rc<Self>, test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        match self.made_by {
            Fixed::Empty => Ok(false),
            Fixed::Copies => super::collection::remove_where(&self.iterator(), test),
            _ => unsupported_operation(),
        }
    }

    fn remove_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.remove_found(other, false)
    }

    fn retain_all(self: Rc<Self>, other: &Collection<T>) -> bool {
        self.remove_found(other, true)
    }

    fn clear(self: Rc<Self>) {
        if self.strict() || !self.elements.is_empty() {
            unsupported_operation();
        }
    }
}

impl<T: Object> FixedList<T> {
    fn remove_found(self: Rc<Self>, other: &Collection<T>, keep: bool) -> bool {
        if self.strict() || self.elements.iter().any(|x| other.contains(x) != keep) {
            unsupported_operation();
        }
        false
    }
}

impl<T: Object> ListOps<T> for FixedList<T> {
    fn list(self: Rc<Self>) -> List<T> {
        List(self)
    }

    fn get(&self, index: i32) -> Result<T, Throwable> {
        let size = self.size();
        if let Some(x) = usize::try_from(index)
            .ok()
            .and_then(|i| self.elements.get(i))
        {
            return Ok(x.clone());
        }
        Err(match self.made_by {
            Fixed::Of if (1..=2).contains(&size) => {
                index_out_of_bounds(&format!("Index: {index} Size: {size}"))
            }
            Fixed::Of | Fixed::Streamed => bad_index(index, self.elements.len()),
            Fixed::PartOf | Fixed::PartOfStreamed | Fixed::Copies => no_element(index, size),
            Fixed::Empty => index_out_of_bounds(&format!("Index: {index}")),
            Fixed::Single => outside(index, size),
        })
    }

    fn insert_all(&self, index: i32, other: &Collection<T>) -> Result<bool, Throwable> {
        if self.strict() {
            unsupported_operation();
        }
        super::list::check_position(index, self.size())?;
        Ok(add_none(other))
    }

    fn index_of(self: Rc<Self>, x: &T) -> i32 {
        self.null_free(x);
        self.place(x, false)
    }

    fn last_index_of(self: Rc<Self>, x: &T) -> i32 {
        self.null_free(x);
        self.place(x, true)
    }

    fn sort(self: Rc<Self>, by: Option<&Comparator<T>>) {
        match self.made_by {
            Fixed::Empty | Fixed::Single => {}
            Fixed::Copies => super::list::sort_copy(&self.list(), by),
            _ => unsupported_operation(),
        }
    }

    fn replace_all(self: Rc<Self>, change: &mut Change<'_, T>) -> Result<(), Throwable> {
        match self.made_by {
            Fixed::Empty => Ok(()),
            Fixed::Copies => self.walk(false).replace_all(change),
            _ => unsupported_operation(),
        }
    }

    fn sub_list(self: Rc<Self>, from: i32, to: i32) -> Result<List<T>, Throwable> {
        let made_by = match self.made_by {
            Fixed::Of | Fixed::PartOf => Fixed::PartOf,
            Fixed::Streamed | Fixed::PartOfStreamed => Fixed::PartOfStreamed,
            Fixed::Copies => Fixed::Copies,
            Fixed::Empty | Fixed::Single => {
                return super::sub_list::Sub::of(self.list(), from, to);
            }
        };
        check_range(from, to, self.size())?;
        let elements = self.elements[from as usize..to as usize].to_vec();
        Ok(fixed(made_by, elements))
    }

    fn walk(self: Rc<Self>, back: bool) -> Walk<T> {
        let fixed = self.strict();
        let mut walk = Walk::new(self.list(), back);
        walk.fixed = fixed;
        walk
    }

    fn take_end(&self, last: bool) -> Result<T, Throwable> {
        match self.elements.is_empty() && !self.strict() {
            true => Err(no_such_element()),
            false => self.take(i32::from(last)),
        }
    }

    fn kind(&self) -> ListKind {
        match self.strict() {
            true => ListKind::Fixed,
            false => ListKind::Plain,
        }
    }

    fn manner(&self) -> Manner {
        match self.strict() {
            true => Manner::Array,
            false => Manner::Abstract,
        }
    }

    fn refuses_changes(&self) -> bool {
        self.strict()
    }
}

/// `Arrays.asList(a)`.
pub(super) fn of_array<T: Object>(a: &Array<T>) -> List<T> {
    List(Rc::new(OfArray(a.clone())))
}

struct OfArray<T: Object>(Array<T>);

/// The iterator of a list whose `iterator()` is not a `listIterator()`.
struct Places<T: Object> {
    walk: Walk<T>,
    /// Whether `remove` is written, and refuses.
    fixed: bool,
}

impl<T: Object> Iterate<T> for Places<T> {
    fn has_next(&self) -> bool {
        self.walk.has_next()
    }

    fn next(&self) -> Result<T, Throwable> {
        if !self.has_next() {
            return Err(no_such_element());
        }
        self.walk.next()
    }

    fn remove(&self) -> Result<(), Throwable> {
        if self.fixed {
            unsupported_operation();
        }
        // The one of `emptyList`.
        Err(illegal_state())
    }
}

/// The iterator of `Arrays.asList`, whose `remove` is that of `Iterator`.
struct ArrayPlaces<T: Object>(Places<T>);

impl<T: Object> Iterate<T> for ArrayPlaces<T> {
    fn has_next(&self) -> bool {
        self.0.has_next()
    }

    fn next(&self) -> Result<T, Throwable> {
        self.0.next()
    }
}

impl<T: Object> CollectionOps<T> for OfArray<T> {
    fn class_name(&self) -> &'static str {
        "java.util.Arrays$ArrayList"
    }

    fn sort_of(&self) -> Sort {
        Sort::List
    }

    fn as_list(self: Rc<Self>) -> Option<List<T>> {
        Some(self.list())
    }

    fn size(&self) -> i32 {
        self.0.length()
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        let walk = self.walk(false);
        Iterator::new(ArrayPlaces(Places { walk, fixed: true }))
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        self.0.to_vec()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.index_of(x) >= 0
    }

    fn clear(self: Rc<Self>) {
        self.remove_range(0, self.size());
    }
}

impl<T: Object> ListOps<T> for OfArray<T> {
    fn list(self: Rc<Self>) -> List<T> {
        List(self)
    }

    fn get(&self, index: i32) -> Result<T, Throwable> {
        self.0.get(index)
    }

    fn set(&self, index: i32, x: T) -> Result<T, Throwable> {
        let old = self.0.get(index)?;
        self.0.set(index, x)?;
        Ok(old)
    }

    fn sort(self: Rc<Self>, by: Option<&Comparator<T>>) {
        sorting::sort(self.0.places(), 0, self.0.length() as usize, by, &|| ());
    }

    fn manner(&self) -> Manner {
        Manner::Abstract
    }
}

/// `Collections.unmodifiableList(list)`.
pub(super) fn read_only<T: Object>(list: &List<T>) -> List<T> {
    match list.0.is_read_only() {
        true => list.clone(),
        false => List(Rc::new(ReadOnly(list.clone()))),
    }
}

struct ReadOnly<T: Object>(List<T>);

impl<T: Object> CollectionOps<T> for ReadOnly<T> {
    fn class_name(&self) -> &'static str {
        "java.util.Collections$UnmodifiableRandomAccessList"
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

    fn viewed(&self) -> Option<Collection<T>> {
        Some(self.0.to_collection())
    }

    fn iterator(self: Rc<Self>) -> Iterator<T> {
        super::fixed_set::read_only_iterator(self.0.iterator())
    }

    fn to_vec(self: Rc<Self>) -> Vec<T> {
        self.0.0.clone().to_vec()
    }

    fn contains(self: Rc<Self>, x: &T) -> bool {
        self.0.contains(x)
    }

    fn add_all(self: Rc<Self>, _other: &Collection<T>) -> bool {
        unsupported_operation()
    }

    fn remove(self: Rc<Self>, _x: &T) -> bool {
        unsupported_operation()
    }

    fn remove_if(self: Rc<Self>, _test: &mut Test<'_, T>) -> Result<bool, Throwable> {
        unsupported_operation()
    }

    fn remove_all(self: Rc<Self>, _other: &Collection<T>) -> bool {
        unsupported_operation()
    }

    fn retain_all(self: Rc<Self>, _other: &Collection<T>) -> bool {
        unsupported_operation()
    }

    fn clear(self: Rc<Self>) {
        unsupported_operation()
    }

    fn source(self: Rc<Self>) -> Start<T> {
        self.0.0.clone().source()
    }

    fn for_each(self: Rc<Self>, action: &mut Action<'_, T>) -> Result<(), Throwable> {
        self.0.0.clone().for_each(action)
    }
}

impl<T: Object> ListOps<T> for ReadOnly<T> {
    fn list(self: Rc<Self>) -> List<T> {
        List(self)
    }

    fn get(&self, index: i32) -> Result<T, Throwable> {
        self.0.get(index)
    }

    fn insert_all(&self, _index: i32, _other: &Collection<T>) -> Result<bool, Throwable> {
        unsupported_operation()
    }

    fn index_of(self: Rc<Self>, x: &T) -> i32 {
        self.0.index_of(x)
    }

    fn last_index_of(self: Rc<Self>, x: &T) -> i32 {
        self.0.last_index_of(x)
    }

    fn sort(self: Rc<Self>, _by: Option<&Comparator<T>>) {
        unsupported_operation()
    }

    fn replace_all(self: Rc<Self>, _change: &mut Change<'_, T>) -> Result<(), Throwable> {
        unsupported_operation()
    }

    fn sub_list(self: Rc<Self>, from: i32, to: i32) -> Result<List<T>, Throwable> {
        Ok(List(Rc::new(ReadOnly(self.0.sub_list(from, to)?))))
    }

    fn walk(self: Rc<Self>, back: bool) -> Walk<T> {
        let mut walk = self.0.0.clone().walk(back);
        walk.fixed = true;
        walk
    }

    fn is_read_only(&self) -> bool {
        true
    }
}
