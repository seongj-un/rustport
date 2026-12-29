//! What `Set.of`, `Map.of` and `containsValue` ask on their way, also when
//! an `equals` changes the map, and what a part of a tree says of its size.
//! Every text is what JDK 25 prints for the same calls.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::super::{Show, jvm};
use super::held::stopped;
use super::{call, illegal_state};
use jvm::{
    ArrayList, Comparator, HashMap, HashSet, JString, LinkedHashMap, LinkedHashSet, LinkedList,
    List, Map, Object, OrThrow, PriorityQueue, Set, TreeMap, TreeSet, collections, collectors,
    hash,
};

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
    let made = keys.stream().collect(&collectors::to_unmodifiable_set());
    let made = made.or_throw();
    for set in [&copy, &sure, &made] {
        assert!(set.contains(&key("I", 53)) && !set.contains(&key("g", 0)));
    }
    let map = collectors::to_unmodifiable_map(Ok, |_: Key| Ok(1));
    let map = keys.stream().collect(&map).or_throw();
    assert_eq!(map.get(&key("I", 53)), Some(1));
    assert_eq!(stopped(|| copy.contains(&key("I", 0))), what);
    assert_eq!(stopped(|| made.contains(&key("I", 0))), what);
    assert_eq!(stopped(|| map.get(&key("I", 0))), what);
    assert!(sure.contains(&key("I", 0)));
}

fn put(map: &Map<i32, Key>, from: i32, to: i32) {
    const NAMES: [&str; 11] = [
        "n20", "n21", "n22", "n23", "n24", "n25", "n26", "n27", "n28", "n29", "?",
    ];
    for n in from..to {
        let name = match n {
            0 => "n0",
            9 => "n9",
            n => NAMES[(n - 20) as usize],
        };
        map.put(n, key(name, n));
    }
}

fn fill(map: &Map<i32, Key>) {
    for (n, name) in (1..).zip(["a", "b", "c", "d", "e"]) {
        map.put(n, key(name, n));
    }
}

#[test]
fn contains_value_goes_on_when_an_equals_changes_the_map() {
    let told = Told::default();
    let used = || LinkedHashMap::with_access_order(16, 0.75, true).or_throw();
    let kinds: [(&str, &dyn Fn() -> Map<i32, Key>); 4] = [
        ("hash", &|| HashMap::new()),
        ("linked", &|| LinkedHashMap::new()),
        ("used", &used),
        ("tree", &|| TreeMap::new().into()),
    ];
    type Change = fn(&Map<i32, Key>);
    let changes: [(&str, &'static str, Change); 10] = [
        ("remove 1", "q", |map| _ = map.remove(&1)),
        ("remove 2", "q", |map| _ = map.remove(&2)),
        ("remove 4", "q", |map| _ = map.remove(&4)),
        ("clear", "q", |map| map.clear()),
        ("put", "q", |map| put(map, 9, 10)),
        ("grow", "q", |map| put(map, 20, 30)),
        ("get", "q", |map| _ = map.get(&1)),
        ("again", "q", |map| {
            map.remove(&1);
            put(map, 0, 1);
        }),
        ("found", "B", |map| _ = map.remove(&3)),
        ("remove both", "q", |map| {
            map.remove(&2);
            map.remove(&1);
        }),
    ];
    for (kind, new) in kinds {
        for (what, name, change) in changes {
            let (map, asked) = (new(), key(name, 0));
            let first = || {
                let map = map.clone();
                CHANGE.set(Some(Rc::new(move || change(&map))));
            };
            fill(&map);
            if (kind, what) == ("tree", "clear") {
                first();
                let what = "an equals that clears the TreeMap which asks it";
                let stop = stopped(|| map.contains_value(&asked));
                assert_eq!(stop.as_deref(), Some(what));
                continue;
            }
            told.tell(&format!("{kind} {what}"), || {
                first();
                map.contains_value(&asked)
            });
            fill(&map);
            told.tell(&format!("{kind} {what} view"), || {
                first();
                map.values().contains(&asked)
            });
        }
    }
    let map = TreeMap::new();
    fill(&map);
    told.tell("part", || {
        let same = map.clone();
        CHANGE.set(Some(Rc::new(move || _ = same.remove(&4))));
        map.head_map(&4).contains_value(&key("q", 0))
    });
    told.is(VALUES);
}

/// A comparator can empty the list that the queue is filled from.
#[test]
fn a_queue_says_whether_an_element_came() {
    let told = Told::default();
    let clears = |list: &List<i32>| {
        let list = list.clone();
        let queue = PriorityQueue::with_comparator(&Comparator::new(move |a: i32, b: i32| {
            list.clear();
            Ok(a - b)
        }));
        queue.add(7);
        queue
    };
    let from = LinkedList::from(&List::of([3, 1, 2]));
    let queue = clears(&from.clone().into());
    let add = || {
        let added = queue.add_all(&from);
        format!("{added} {}", queue.to_jstring())
    };
    told.tell("queue", add);
    told.tell("queue none", add);
    let list = ArrayList::from(&List::of([3, 1, 2]));
    let queue = clears(&list);
    told.tell("queue list", || queue.add_all(&list));
    told.tell("queue after", || queue.to_jstring());
    told.is(QUEUE);
}

/// A part of a tree that threw while it counted says 0 until the tree
/// changes, and a copy of it has as many entries as it says.
#[test]
fn a_copy_of_a_part_has_as_many_entries_as_the_part_says() {
    let told = Told::default();
    let fails = Rc::new(Cell::new(false));
    let now = fails.clone();
    let by = Comparator::new(move |a: i32, b: i32| match now.get() {
        true => Err(illegal_state("no order")),
        false => Ok(a - b),
    });
    let map = TreeMap::with_comparator(&by);
    let put = |n: i32| map.put(n, JString::from(format!("v{n}").as_str()));
    (1..5).for_each(|n| _ = put(n));
    let part = map.sub_map(&2, &5).or_throw();
    fails.set(true);
    told.tell("size", || part.size());
    fails.set(false);
    told.tell("size after", || part.size());
    told.tell("copy", || TreeMap::from(&part).to_jstring());
    let any: Map<i32, JString> = part.clone().into();
    told.tell("copy of any", || TreeMap::from(&any).to_jstring());
    told.tell("copy put", || {
        let to = TreeMap::with_comparator(&by);
        to.put_all(&part);
        to.to_jstring()
    });
    put(9);
    told.tell("size later", || {
        let size = part.size();
        format!("{size} {}", TreeMap::from(&part).to_jstring())
    });
    told.is(PARTS);
}

/// `addAll` of a sorted set to an empty `TreeSet` counts as no change, so a
/// part of it goes on with the size that it knows.
#[test]
fn a_part_of_an_empty_set_keeps_its_size_when_a_sorted_set_comes() {
    let told = Told::default();
    let show = |part: &TreeSet<i32>| format!("{} {}", part.size(), part.to_jstring());
    let sorted = |elements: &[i32]| TreeSet::from(&List::of(elements.to_vec()));
    let set = TreeSet::new();
    let head = set.head_set(&3);
    told.tell("head", || show(&head));
    told.tell("filled", || {
        format!("{} {}", set.add_all(&sorted(&[1, 2, 5])), set.size())
    });
    told.tell("head after", || {
        format!("{} {}", show(&head), head.is_empty())
    });
    told.tell("copy", || {
        let copies = (TreeSet::from(&head), ArrayList::from(&head));
        format!("{} {}", copies.0.to_jstring(), copies.1.to_jstring())
    });
    set.add(0);
    told.tell("head later", || show(&head));
    let one = TreeSet::new();
    let low = one.head_set(&3);
    told.tell("list", || {
        let size = low.size();
        let added = one.add_all(&List::of([1, 2, 5]));
        format!("{size} {added} {}", low.size())
    });
    let map = TreeMap::new();
    let below = map.head_map(&3);
    told.tell("map", || {
        let size = below.size();
        map.put_all(&TreeMap::from(&Map::of([(1, 1), (2, 2), (5, 5)])));
        format!("{size} {}", below.size())
    });
    let walked = TreeSet::new();
    let it = walked.iterator();
    walked.add_all(&sorted(&[1, 2]));
    told.tell("iterator", || {
        let has_next = it.has_next();
        format!("{has_next} {}", it.next().or_throw())
    });
    told.is(SETS);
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

const VALUES: &str = "\
hash remove 1:false q=a q=b q=c q=d q=e\n\
hash remove 1 view:false q=a q=b q=c q=d q=e\n\
hash remove 2:false q=a q=c q=d q=e\n\
hash remove 2 view:false q=a q=c q=d q=e\n\
hash remove 4:false q=a q=b q=c q=e\n\
hash remove 4 view:false q=a q=b q=c q=e\n\
hash clear:false q=a\n\
hash clear view:false q=a\n\
hash put:false q=a q=b q=c q=d q=e q=n9\n\
hash put view:false q=a q=b q=c q=d q=e q=n9\n\
hash grow:false q=a\n\
hash grow view:false q=a q=b q=c q=d q=e q=n20 q=n21 q=n22 q=n23 q=n24 q=n25 q=n26 q=n27 q=n28 q=n29\n\
hash get:false q=a q=b q=c q=d q=e\n\
hash get view:false q=a q=b q=c q=d q=e\n\
hash again:false q=a q=b q=c q=d q=e\n\
hash again view:false q=n0 q=b q=c q=d q=e\n\
hash found:true B=a B=b\n\
hash found view:true B=a B=b\n\
hash remove both:false q=a q=c q=d q=e\n\
hash remove both view:false q=a q=c q=d q=e\n\
linked remove 1:false q=a\n\
linked remove 1 view:false q=b q=c q=d q=e\n\
linked remove 2:false q=a q=c q=d q=e\n\
linked remove 2 view:false q=a q=c q=d q=e\n\
linked remove 4:false q=a q=b q=c q=e\n\
linked remove 4 view:false q=a q=b q=c q=e\n\
linked clear:false q=a q=b q=c q=d q=e\n\
linked clear view:false q=a q=b q=c q=d q=e\n\
linked put:false q=a q=b q=c q=d q=e q=n9\n\
linked put view:false q=a q=b q=c q=d q=e q=n9\n\
linked grow:false q=a q=b q=c q=d q=e q=n20 q=n21 q=n22 q=n23 q=n24 q=n25 q=n26 q=n27 q=n28 q=n29\n\
linked grow view:false q=a q=b q=c q=d q=e q=n20 q=n21 q=n22 q=n23 q=n24 q=n25 q=n26 q=n27 q=n28 q=n29\n\
linked get:false q=a q=b q=c q=d q=e\n\
linked get view:false q=a q=b q=c q=d q=e\n\
linked again:false q=a\n\
linked again view:false q=b q=c q=d q=e q=n0\n\
linked found:true B=a B=b\n\
linked found view:true B=a B=b\n\
linked remove both:false q=a\n\
linked remove both view:false q=c q=d q=e\n\
used remove 1:false q=a\n\
used remove 1 view:false q=a\n\
used remove 2:false q=a q=c q=d q=e\n\
used remove 2 view:false q=a q=c q=d q=e\n\
used remove 4:false q=a q=b q=c q=e\n\
used remove 4 view:false q=a q=b q=c q=e\n\
used clear:false q=a q=b q=c q=d q=e\n\
used clear view:false q=a q=b q=c q=d q=e\n\
used put:false q=a q=b q=c q=d q=e q=n9\n\
used put view:false q=n9\n\
used grow:false q=a q=b q=c q=d q=e q=n20 q=n21 q=n22 q=n23 q=n24 q=n25 q=n26 q=n27 q=n28 q=n29\n\
used grow view:false q=n20 q=n21 q=n22 q=n23 q=n24 q=n25 q=n26 q=n27 q=n28 q=n29\n\
used get:false q=a\n\
used get view:false q=a\n\
used again:false q=a\n\
used again view:false q=n0\n\
used found:true B=a B=b\n\
used found view:true B=a B=b\n\
used remove both:false q=a\n\
used remove both view:false q=a\n\
tree remove 1:false q=a\n\
tree remove 1 view:false q=a\n\
tree remove 2:false q=a q=c q=d q=e\n\
tree remove 2 view:false q=a q=c q=d q=e\n\
tree remove 4:false q=a q=b q=c q=e\n\
tree remove 4 view:false q=a q=b q=c q=e\n\
tree put:false q=a q=b q=c q=d q=e q=n9\n\
tree put view:false q=a q=b q=c q=d q=e q=n9\n\
tree grow:false q=a q=b q=c q=d q=e q=n20 q=n21 q=n22 q=n23 q=n24 q=n25 q=n26 q=n27 q=n28 q=n29\n\
tree grow view:false q=a q=b q=c q=d q=e q=n20 q=n21 q=n22 q=n23 q=n24 q=n25 q=n26 q=n27 q=n28 q=n29\n\
tree get:false q=a q=b q=c q=d q=e\n\
tree get view:false q=a q=b q=c q=d q=e\n\
tree again:false q=a\n\
tree again view:false q=n0 q=b q=c q=d q=e\n\
tree found:true B=a B=b\n\
tree found view:true B=a B=b\n\
tree remove both:false q=a\n\
tree remove both view:false q=a\n\
part:java.util.ConcurrentModificationException q=a\n\
";

const QUEUE: &str = "\
queue:true [3, 7]\n\
queue none:false [3, 7]\n\
queue list:java.util.ConcurrentModificationException\n\
queue after:[3, 7]\n\
";

const PARTS: &str = "\
size:java.lang.IllegalStateException: no order\n\
size after:0\n\
copy:{}\n\
copy of any:{2=v2, 3=v3, 4=v4}\n\
copy put:{2=v2, 3=v3, 4=v4}\n\
size later:3 {2=v2, 3=v3, 4=v4}\n\
";

const SETS: &str = "\
head:0 []\n\
filled:true 3\n\
head after:0 [1, 2] false\n\
copy:[1, 2] [1, 2]\n\
head later:3 [0, 1, 2]\n\
list:0 true 2\n\
map:0 2\n\
iterator:java.util.NoSuchElementException\n\
";

/// An entry of a view that cannot change its map is another object in each
/// walk, and equal to itself whatever its value says.
#[test]
fn an_entry_of_a_view_is_not_asked_about_itself() {
    let map = HashMap::from(&Map::of([("k".into(), never("v", 1))]));
    let tree = TreeMap::from(&map);
    let sorted = collections::unmodifiable_sorted_map(&tree);
    let told = |map: &Map<JString, Key>| {
        let next = || map.entry_set().iterator().next().or_throw();
        let (one, again) = (next(), next());
        let streamed = map
            .entry_set()
            .stream()
            .find_first()
            .or_throw()
            .get()
            .or_throw();
        LOG.take();
        let mut is = Vec::new();
        for other in [&one, &again, &streamed] {
            is.extend([one.equals(other), one.same(other)]);
        }
        let is = is.iter().map(|is| if *is { 'y' } else { 'n' });
        is.collect::<String>() + " " + LOG.take().trim()
    };
    assert_eq!(told(&map), "yyyyyy ");
    assert_eq!(told(&tree), "nynyny v=v v=v v=v");
    for view in [
        collections::unmodifiable_map(&map),
        collections::unmodifiable_map(&tree),
        collections::unmodifiable_map(&sorted),
        sorted.into(),
    ] {
        assert_eq!(told(&view), "yynnnn v=v v=v");
    }
}
