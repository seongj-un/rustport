//! What `Set.of`, `Map.of` and `containsValue` ask on their way, also when
//! an `equals` changes the map, and what a part of a tree says of its size.
//! Every text is what JDK 25 prints for the same calls.

use std::cell::RefCell;
use std::rc::Rc;

use super::super::{Show, jvm};
use super::call;
use super::held::stopped;
use jvm::{ArrayList, HashMap, HashSet, JString, LinkedHashSet, List, Map, Object, Set, hash};

thread_local! {
    static LOG: RefCell<String> = const { RefCell::new(String::new()) };
    static CHANGE: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Equal by the letters in any case, or to nothing. The hash code is given,
/// or it is that of an object, which changes from run to run.
#[derive(Clone)]
struct Key(Rc<(&'static str, Option<i32>, bool)>);

fn key(name: &'static str, hash: i32) -> Key {
    Key(Rc::new((name, Some(hash), false)))
}

fn never(name: &'static str, hash: i32) -> Key {
    Key(Rc::new((name, Some(hash), true)))
}

fn hashless(name: &'static str) -> Key {
    Key(Rc::new((name, None, false)))
}

impl Object for Key {
    fn class_name(&self) -> &str {
        "Key"
    }

    fn equals(&self, other: &Key) -> bool {
        LOG.with_borrow_mut(|log| *log += &format!("{}={} ", self.0.0, other.0.0));
        let change = CHANGE.take();
        if let Some(change) = change {
            change();
        }
        !self.0.2 && self.0.0.eq_ignore_ascii_case(other.0.0)
    }

    fn hash_code(&self) -> i32 {
        LOG.with_borrow_mut(|log| *log += &format!("#{} ", self.0.0));
        self.0.1.unwrap_or_else(|| hash::identity(&self.0))
    }

    fn to_jstring(&self) -> JString {
        self.0.0.into()
    }

    fn same(&self, other: &Key) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn asks(&self) -> bool {
        true
    }
}

/// The lines of a program.
#[derive(Default)]
struct Told(RefCell<String>);

impl Told {
    /// What a call gives, and what it asks.
    fn tell<T: Show>(&self, what: &str, body: impl FnOnce() -> T) {
        LOG.take();
        let got = call(|| Ok(body()));
        CHANGE.take();
        let line = format!("{what}:{} {}", &got[1..], LOG.take());
        *self.0.borrow_mut() += &(line.trim().to_string() + "\n");
    }

    /// What it gives where the JDK asks in an order that changes from run to
    /// run.
    fn answer<T: Show>(&self, what: &str, body: impl FnOnce() -> T) {
        let line = format!("{what}:{}\n", body().show());
        *self.0.borrow_mut() += &line;
    }

    fn is(self, want: &str) {
        assert_eq!(self.0.into_inner(), want);
    }
}

fn linked_set(elements: [&Key; 3]) -> Set<Key> {
    LinkedHashSet::from(&List::of(elements.map(Key::clone)))
}

#[test]
fn a_set_and_a_map_of_ask_every_key_on_the_way() {
    let told = Told::default();
    let (a, b, c) = (never("a", 1), never("b", 1), never("c", 1));
    let abc = || [&a, &b, &c].map(Key::clone);
    told.tell("never", || Set::of(abc()).contains(&a));
    told.tell("never get", || {
        Map::of([(a.clone(), 1), (b.clone(), 2)]).get(&a)
    });
    // Six places: these begin in the last one and go on in the first.
    let (d, e, f, g) = (key("d", 5), key("e", 11), key("f", -1), key("g", 0));
    let set = || Set::of([&d, &e, &f].map(Key::clone));
    told.tell("made", || {
        set();
        ""
    });
    let set = set();
    told.tell("itself", || set.contains(&f));
    told.tell("equal", || set.contains(&key("E", 5)));
    told.tell("not there", || set.contains(&g));
    told.tell("other place", || set.contains(&key("h", 3)));
    told.tell("wrong hash", || set.contains(&key("F", 3)));
    told.tell("near hash", || set.contains(&key("F", 0)));
    let with = |hash: i32| Set::of([d.clone(), e.clone(), key("D", hash)]);
    told.tell("again", || with(5).size());
    told.tell("again elsewhere", || with(2).size());
    told.tell("hash", || set.hash_code());
    told.tell("equals", || set.equals(&linked_set([&f, &e, &d])));
    told.answer("equals it", || linked_set([&f, &e, &d]).equals(&set));
    told.tell("copy", || Set::copy_of(&linked_set([&f, &e, &d])).size());

    // Eight places for the four keys of a map.
    let numbers = |keys: [&Key; 4]| Map::of(keys.map(Key::clone).into_iter().zip(1..));
    told.tell("made map", || {
        numbers([&d, &e, &f, &g]);
        ""
    });
    let (x, y, z) = (key("x", 9), key("y", 8), key("z", 10));
    let entries = [(&d, &x), (&e, &y), (&f, &z)];
    let map = Map::of(entries.map(|(key, value)| (key.clone(), value.clone())));
    let text = |key: Option<Key>| key.map(|key| key.to_jstring());
    told.tell("get", || text(map.get(&key("E", 5))));
    told.tell("get itself", || text(map.get(&f)));
    told.tell("get none", || text(map.get(&g)));
    told.tell("get or", || {
        map.get_or_default(&key("h", 3), x.clone()).to_jstring()
    });
    told.tell("key", || map.contains_key(&e));
    told.tell("value", || map.contains_value(&key("Z", 0)));
    told.tell("no value", || map.contains_value(&d));
    told.tell("values", || map.values().contains(&y));
    told.tell("map hash", || map.hash_code());
    told.tell("map again", || {
        Map::of([(d.clone(), 1), (e.clone(), 2), (key("D", 5), 3)]).size()
    });
    told.answer("map equals", || map.equals(&HashMap::from(&map)));
    told.answer("copy map", || Map::copy_of(&HashMap::from(&map)).size());
    told.tell("entries", || {
        let entries = [Map::entry(d.clone(), 1), Map::entry(e.clone(), 2)];
        Map::of_entries(entries).get(&e)
    });
    told.is(OF);
}

/// Where the hash codes change from run to run, so do the keys that the JDK
/// asks. The answer does not when equal keys have the same hash code.
#[test]
fn a_set_of_stops_where_the_answer_changes_from_run_to_run() {
    let (a, b, c, d) = (hashless("a"), hashless("b"), hashless("c"), hashless("d"));
    let keys = [&a, &b, &c].map(Key::clone);
    let (set, copy) = (
        Set::of(keys.clone()),
        Set::copy_of(&HashSet::from(&List::of(keys.clone()))),
    );
    let map = Map::of(keys.clone().into_iter().zip(1..));
    for set in [&set, &copy] {
        assert!([&a, &b, &c].into_iter().all(|x| set.contains(x)));
        assert!(!set.contains(&d));
        assert_eq!(set.size(), 3);
    }
    assert_eq!((map.get(&b), map.get(&d)), (Some(2), None));
    let what = "an equals of the keys of Set.of or Map.of that their hashCode does not fit, where the answer changes from run to run,";
    let what = Some(what.to_string());
    assert_eq!(stopped(|| set.contains(&hashless("A"))), what);
    assert_eq!(stopped(|| map.get(&hashless("C"))), what);
    let twice = || Set::of([a.clone(), b.clone(), hashless("B")]);
    assert_eq!(stopped(twice), what);
    // The keys of a `Map.of` come in another order in every run, so `i` is in
    // the first place in one and `d` in another.
    let (d, e, i) = (key("d", 5), key("e", 11), key("i", 53));
    let list = ArrayList::from(&List::of([&d, &e, &i].map(Key::clone)));
    let keys = Map::of([(d, 1), (e, 2), (i, 3)]).key_set();
    let (copy, sure) = (Set::copy_of(&keys), Set::copy_of(&list));
    for set in [&copy, &sure] {
        assert!(set.contains(&key("I", 53)) && !set.contains(&key("g", 0)));
    }
    assert_eq!(stopped(|| copy.contains(&key("I", 0))), what);
    assert!(sure.contains(&key("I", 0)));
}

const OF: &str = "\
never:false #a #b b=a #c c=a c=b #a a=a a=b a=c\n\
never get:null #a #b b=a #a a=a a=b\n\
made: #d #e e=d #f f=d f=e\n\
itself:true #f f=d f=e f=f\n\
equal:true #E E=d E=e\n\
not there:false #g g=e g=f\n\
other place:false #h\n\
wrong hash:false #F\n\
near hash:true #F F=e F=f\n\
again:java.lang.IllegalArgumentException: duplicate element: D #d #e e=d #D D=d\n\
again elsewhere:3 #d #e e=d #D\n\
hash:15 #e #f #d\n\
equals:true #f #e #d #f f=d f=e f=f #e e=d e=e #d d=d\n\
equals it:true\n\
copy:3 #f #e #d #f #e #d #f #d d=f #e e=f e=d\n\
made map: #d #e #f #g\n\
get:y #E E=d E=e\n\
get itself:z #f f=d f=e f=f\n\
get none:null #g g=e g=f\n\
get or:x #h\n\
key:true #e e=d e=e\n\
value:true Z=y Z=z\n\
no value:false d=y d=z d=x\n\
values:true y=y\n\
map hash:4 #e #y #f #z #d #x\n\
map again:java.lang.IllegalArgumentException: duplicate key: D #d #e e=d #D D=d\n\
map equals:true\n\
copy map:3\n\
entries:2 #d #e #e e=e\n\
";
