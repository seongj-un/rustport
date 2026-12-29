//! `java.util.EnumMap`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::entry::{Pair, Slot, State};
use super::exceptions::{illegal_argument, illegal_state, no_such_element};
use super::map::{By, Groups, MapOps, Unfilled, View};
use super::{Entry, Enum, Iterate, Iterator, Map, Object, Throwable};

/// Makes a `Map<K, V>` in the order of an enum's constants:
/// `EnumMap::new()`.
pub struct EnumMap;

#[allow(clippy::new_ret_no_self)]
impl EnumMap {
    /// `new EnumMap<>(Color.class)`.
    pub fn new<K: Enum, V: Object>() -> Map<K, V> {
        Map(Rc::new(EnumTable {
            places: RefCell::new(vec![None; K::values().len()]),
            size: Cell::new(0),
            unfilled: Unfilled::default(),
        }))
    }

    /// `new EnumMap<>(map)`: `IllegalArgumentException` for an empty map
    /// that is no `EnumMap`.
    pub fn from<K: Enum, V: Object>(map: &Map<K, V>) -> Result<Map<K, V>, Throwable> {
        if map.is_empty() && map.0.class_name() != CLASS {
            return Err(illegal_argument("Specified map is empty"));
        }
        let copy = EnumMap::new();
        copy.put_all(map);
        Ok(copy)
    }
}

const CLASS: &str = "java.util.EnumMap";

/// A place for each constant. Its iterators do not look for changes. An
/// entry whose key was removed keeps its place while the program holds it:
/// it shows a value that is put there later.
struct EnumTable<K, V> {
    places: RefCell<Vec<Slot<K, V>>>,
    size: Cell<i32>,
    unfilled: Unfilled,
}

impl<K: Enum, V: Object> EnumTable<K, V> {
    /// The first entry from the constant `from` on, and its place.
    fn next_from(&self, from: usize) -> Option<(usize, Rc<Pair<K, V>>)> {
        self.unfilled.check();
        let places = self.places.borrow();
        let mut rest = places.iter().enumerate().skip(from);
        rest.find_map(|(i, pair)| Some((i, pair.clone().filter(is_there)?)))
    }

    fn take(&self, at: usize) -> Option<V> {
        self.unfilled.check();
        let place = &mut self.places.borrow_mut()[at];
        let pair = place.as_ref().filter(|pair| is_there(pair))?;
        self.size.set(self.size.get() - 1);
        let value = pair.value();
        pair.set_state(State::Gone);
        if Rc::strong_count(pair) == 1 {
            *place = None;
        }
        Some(value)
    }
}

fn is_there<K: Enum, V: Object>(pair: &Rc<Pair<K, V>>) -> bool {
    pair.state() == State::There
}

impl<K: Enum, V: Object> MapOps<K, V> for EnumTable<K, V> {
    fn class_name(&self) -> &'static str {
        CLASS
    }

    fn view_class(&self, view: View) -> &'static str {
        match view {
            View::Keys => "java.util.EnumMap$KeySet",
            View::Values => "java.util.EnumMap$Values",
            View::Entries => "java.util.EnumMap$EntrySet",
        }
    }

    fn size(&self) -> i32 {
        self.unfilled.check();
        self.size.get()
    }

    fn find(&self, key: &K) -> Option<Rc<Pair<K, V>>> {
        self.unfilled.check();
        let place = &self.places.borrow()[key.ordinal() as usize];
        place.clone().filter(is_there)
    }

    /// Here the value of the entry is asked.
    fn contains_entry(&self, entry: &Entry<K, V>) -> bool {
        let pair = self.find(&entry.get_key());
        pair.is_some_and(|pair| entry.get_value().equals(&pair.value()))
    }

    fn walk(self: Rc<Self>) -> Iterator<Rc<Pair<K, V>>> {
        Iterator::new(Places {
            table: self,
            next: Cell::new(0),
            last: Cell::new(None),
        })
    }

    fn put(&self, key: K, value: V) -> Option<V> {
        if let Some(pair) = self.find(&key) {
            return Some(pair.set_value(value));
        }
        let place = &mut self.places.borrow_mut()[key.ordinal() as usize];
        match place {
            Some(pair) => {
                pair.set_value(value);
                pair.set_state(State::There);
            }
            None => *place = Some(Pair::new(key, value)),
        }
        self.size.set(self.size.get() + 1);
        None
    }

    fn remove(&self, key: &K) -> Option<V> {
        self.take(key.ordinal() as usize)
    }

    fn clear(self: Rc<Self>) {
        let constants = self.places.borrow().len();
        for constant in 0..constants {
            self.take(constant);
        }
    }

    fn copies_entries(&self) -> bool {
        true
    }

    fn groups(self: Rc<Self>) -> Option<Groups<K, V>> {
        let numbers = EnumMap::new();
        self.unfilled.start();
        Some(Groups {
            numbers: numbers.clone(),
            fill: Box::new(move |_, value| {
                let mut entries = Vec::new();
                numbers.for_each(|key, number| {
                    entries.push((key, value(number)?));
                    Ok(())
                })?;
                self.unfilled.end();
                self.put_in_any_order(entries, By::Put);
                Ok(())
            }),
        })
    }

    fn put_in_any_order(&self, entries: Vec<(K, V)>, _by: By) -> bool {
        for (key, value) in entries {
            self.put(key, value);
        }
        true
    }
}

struct Places<K, V> {
    table: Rc<EnumTable<K, V>>,
    next: Cell<usize>,
    last: Cell<Option<usize>>,
}

impl<K: Enum, V: Object> Iterate<Rc<Pair<K, V>>> for Places<K, V> {
    fn has_next(&self) -> bool {
        self.table.next_from(self.next.get()).is_some()
    }

    fn next(&self) -> Result<Rc<Pair<K, V>>, Throwable> {
        let next = self.table.next_from(self.next.get());
        let (at, pair) = next.ok_or_else(no_such_element)?;
        self.last.set(Some(at));
        self.next.set(at + 1);
        Ok(pair)
    }

    fn remove(&self) -> Result<(), Throwable> {
        let last = self.last.take().ok_or_else(illegal_state)?;
        let pair = self.table.places.borrow()[last].clone();
        self.table.take(last);
        self.table.places.borrow_mut()[last] = None;
        if let Some(pair) = pair {
            pair.set_state(State::Removed);
        }
        Ok(())
    }
}
