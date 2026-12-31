//! The small programs of `JvmHeld.java`: collections that a value of the
//! static type `Object` holds, and what a collection asks its elements.
//! Then what stops: a cast without an answer, and an element that changes
//! the collection which asks it, where the JDK reads what is left in an
//! array.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::super::{Cases, Show, jvm, res};
use super::{ASKED_CASES, ASKED_CHANGES, HELD_CASES, call};
use jvm::{
    ArrayDeque, ArrayList, Collection, Comparator, Deque, HashMap, HashSet, JString, LinkedHashMap,
    LinkedHashSet, LinkedList, List, Map, Object, Optional, OrThrow, PriorityQueue, Queue, Set,
    Stack, StringBuilder, ToCollection, TreeMap, TreeSet, V, arrays, collections, objects,
};

/// Classes of a program with a method `value()`, a name that the runtime
/// may not call on them.
#[derive(Clone)]
struct Token(JString, JString);

#[derive(Clone)]
struct Price(i32);

#[derive(Clone)]
struct Label;

#[derive(Clone)]
struct Counter(Rc<Cell<i32>>);

impl Token {
    fn value(&self) -> JString {
        self.1.clone()
    }
}

impl Price {
    fn value(&self) -> i32 {
        self.0
    }
}

impl Label {
    fn value(&self) -> JString {
        "inner".into()
    }
}

impl Counter {
    fn value(&self) -> i32 {
        self.0.set(self.0.get() + 1);
        self.0.get()
    }
}

macro_rules! shown {
    ($($name:ident, $hash:expr, $text:expr;)*) => {$(
        impl Object for $name {
            fn class_name(&self) -> &str {
                stringify!($name)
            }

            fn equals(&self, _: &$name) -> bool {
                unreachable!()
            }

            fn hash_code(&self) -> i32 {
                $hash(self)
            }

            fn to_jstring(&self) -> JString {
                $text(self).as_str().into()
            }
        }
    )*};
}

shown! {
    Token, |_: &_| unreachable!(), |t: &Token| format!("Token[kind={}, value={}]", t.0, t.1);
    Price, |_: &_| unreachable!(), |p: &Price| format!("Price[value={}]", p.0);
    Label, |_: &_| 7, |l: &Label| format!("Label<{}>", l.value());
    Counter, |c: &Counter| c.0.get(), |c: &Counter| format!("at {}", c.0.get());
}

/// What a program shows for some values, one after another.
fn row<const N: usize>(values: [&dyn std::fmt::Display; N]) -> String {
    values.map(ToString::to_string).concat()
}

fn s(text: &str) -> JString {
    text.into()
}

fn list<T: Object, const N: usize>(elements: [T; N]) -> List<T> {
    let list = ArrayList::new();
    for x in elements {
        list.add(x);
    }
    list
}

fn linked<T: Object, const N: usize>(elements: [T; N]) -> LinkedList<T> {
    LinkedList::from(&List::of(elements))
}

fn hashed<T: Object, const N: usize>(elements: [T; N]) -> Set<T> {
    let set = HashSet::new();
    for x in elements {
        set.add(x);
    }
    set
}

fn with<K: Object, W: Object>(map: Map<K, W>, key: K, value: W) -> Map<K, W> {
    map.put(key, value);
    map
}

/// What `everything()` of the JDK's program makes.
fn everything() -> Vec<V> {
    let ab = || [s("a"), s("b")];
    let v_ab = || [jvm::v("a"), jvm::v("b")];
    let (stack, any) = (Stack::new(), LinkedHashSet::new());
    stack.add_all(&List::of(ab()));
    any.add_all(&List::of([jvm::v("b"), jvm::v("a")]));
    let maybe = || [Some(s("a")), None];
    let (one, two) = (jvm::v(&1), jvm::v(&2));
    let numbers = || [one.clone(), two.clone()];
    let ring = || {
        let ring = ArrayDeque::new();
        ring.add_all(&List::of(ab()));
        ring
    };
    let queue = PriorityQueue::new();
    queue.add_all(&List::of(ab()));
    let any_map = || with(HashMap::new::<V, V>(), jvm::v("a"), one.clone());
    let typed = || with(HashMap::new(), s("a"), 1);
    let nested = List::of([s("a")]);
    vec![
        jvm::v(&list(ab())),
        jvm::v(&linked(ab())),
        jvm::v(&stack),
        jvm::v(&List::of(ab())),
        jvm::v(&list(v_ab())),
        jvm::v(&linked([jvm::v("b"), jvm::v("a")])),
        jvm::v(&list(maybe())),
        jvm::v(&list([jvm::v("a"), V::Null])),
        jvm::v(&list([1, 2])),
        jvm::v(&list([1i64, 2])),
        jvm::v(&list(numbers())),
        jvm::v(&ArrayList::new::<JString>()),
        jvm::v(&LinkedList::<i32>::new()),
        jvm::v(&hashed(ab())),
        jvm::v(&any),
        jvm::v(&hashed(maybe())),
        jvm::v(&hashed([V::Null, jvm::v("a")])),
        jvm::v(&hashed([1, 2])),
        jvm::v(&hashed(numbers())),
        jvm::v(&hashed([1i64, 2])),
        jvm::v(&HashSet::new::<JString>()),
        jvm::v(&TreeSet::<i32>::new()),
        jvm::v(&typed()),
        jvm::v(&with(
            LinkedHashMap::new::<V, V>(),
            jvm::v("a"),
            one.clone(),
        )),
        jvm::v(&with(HashMap::new(), s("a"), None::<i32>)),
        jvm::v(&with(HashMap::new::<V, V>(), jvm::v("a"), V::Null)),
        jvm::v(&with(HashMap::new::<V, V>(), jvm::v("b"), V::Null)),
        jvm::v(&with(HashMap::new(), s("a"), 1i64)),
        jvm::v(&HashMap::new::<JString, i32>()),
        jvm::v(&TreeMap::<i32, i32>::new()),
        jvm::v(&ring()),
        jvm::v(&ring()),
        jvm::v(&queue),
        jvm::v(&with(HashMap::new(), 1, s("a")).values()),
        jvm::v(&typed().entry_set()),
        jvm::v(&any_map().entry_set()),
        jvm::v(&with(any_map(), jvm::v("b"), two.clone()).key_set()),
        jvm::v(&list([nested.clone()])),
        jvm::v(&list([List::of([jvm::v("a")])])),
        jvm::v(&list([jvm::v(&nested)])),
        jvm::v(&list([s("a")])),
        jvm::v("a"),
        jvm::v(&1),
        jvm::v(&0x61u16),
        V::Null,
    ]
}

fn bits(all: &[V], is: impl Fn(&V, &V) -> String) -> String {
    let row = |x: &V| all.iter().map(|y| is(x, y)).collect::<String>() + " ";
    all.iter().map(row).collect()
}

fn bit(is: bool) -> String {
    i32::from(is).to_string()
}

#[test]
fn an_object_holds_a_collection_as_in_the_jdk() {
    let mut c = Cases::of(HELD_CASES);
    c.case("equals of what an Object holds", || {
        bits(&everything(), |x, y| bit(objects::equals(x, y)))
    });
    c.case("a sorted one that an Object holds", || {
        let tree = TreeSet::new();
        tree.add_all(&List::of([s("b"), s("a")]));
        let sorted = TreeMap::new();
        sorted.put(s("a"), 1);
        let (tree, sorted) = (jvm::v(&tree), jvm::v(&sorted));
        let strings = jvm::v(&hashed([s("a"), s("b")]));
        let any = jvm::v(&hashed([jvm::v("a"), jvm::v("b")]));
        let one = jvm::v(&hashed([jvm::v("a")]));
        let map = jvm::v(&with(HashMap::new(), s("a"), 1));
        // `sorted.equals(wide)`; the other way round stops.
        let wide = jvm::v(&with(HashMap::new::<V, V>(), jvm::v("a"), jvm::v(&1)));
        row([
            &tree.equals(&tree),
            &tree.equals(&strings),
            &strings.equals(&tree),
            &any.equals(&tree),
            &tree.equals(&one),
            &one.equals(&tree),
            &tree.hash_code(),
            &sorted.equals(&map),
            &map.equals(&sorted),
            &sorted.equals(&wide),
            &sorted.equals(&tree),
            &sorted.hash_code(),
            &tree.to_jstring(),
            &sorted.to_jstring(),
        ])
    });
    c.case("== of what an Object holds", || {
        let l = linked([s("a")]);
        let (as_list, deque): (List<_>, Deque<_>) = (l.clone().into(), l.clone().into());
        let (queue, all): (Queue<_>, _) = (l.clone().into(), l.to_collection());
        let ring = ArrayDeque::new();
        ring.add(s("a"));
        let ring_queue: Queue<_> = ring.clone().into();
        let tree = TreeSet::new();
        tree.add(s("a"));
        let set: Set<_> = tree.clone().into();
        let sorted = TreeMap::<JString, i32>::new();
        let map: Map<_, _> = sorted.clone().into();
        let same = [
            jvm::v(&l),
            jvm::v(&as_list),
            jvm::v(&deque),
            jvm::v(&queue),
            jvm::v(&all),
            jvm::v(&ring),
            jvm::v(&ring_queue),
            jvm::v(&ring.to_collection()),
            jvm::v(&tree),
            jvm::v(&set),
            jvm::v(&tree.to_collection()),
            jvm::v(&sorted),
            jvm::v(&map),
            jvm::v(&LinkedList::from(&l)),
            V::Null,
        ];
        bits(&same, |x, y| bit(x.same(y)) + &bit(objects::equals(x, y)))
    });
    c.case("instanceof of a Collection", || {
        let ab = [s("a"), s("b")];
        let (tree, ring) = (TreeSet::new(), ArrayDeque::new());
        tree.add_all(&List::of(ab.clone()));
        ring.add_all(&List::of(ab.clone()));
        let all: [Collection<JString>; 8] = [
            list(ab.clone()).into(),
            linked(ab.clone()).into(),
            hashed(ab).into(),
            tree.into(),
            ring.into(),
            with(HashMap::new(), 1, s("a")).values(),
            with(HashMap::new(), s("a"), 1).key_set().into(),
            collections::unmodifiable_collection(&ArrayList::new()),
        ];
        let mut text = String::new();
        for c in all {
            let o = jvm::v(&c);
            let is_list = o.downcast::<List<JString>>();
            let is_set = o.downcast::<Set<JString>>();
            let is_all = o.downcast::<Collection<JString>>();
            text += &is_list.map_or("no".into(), |l| format!("list{}", l.at(1)));
            text += &is_set.map_or("no".into(), |s| format!("set{}", s.contains(&"a".into())));
            text += &is_all.map_or(-1, |all| all.size()).to_string();
            text += &o.downcast::<Map<V, V>>().is_some().to_string();
            text += &o.downcast::<JString>().is_some().to_string();
            text += " ";
        }
        let sorted = TreeMap::new();
        sorted.put(s("a"), 1);
        let (map, a) = (jvm::v(&sorted), jvm::v("a"));
        let size = map.downcast::<Map<JString, i32>>().map_or(-1, |m| m.size());
        let array_list = jvm::v(&list([1]));
        text + &row([
            &size,
            &map.downcast::<Collection<V>>().is_some(),
            &map.downcast::<List<V>>().is_some(),
            &a.downcast::<List<V>>().is_some(),
            &a.downcast::<Map<V, V>>().is_some(),
            &map.downcast::<Queue<V>>().is_some(),
            &array_list.downcast::<Deque<i32>>().is_some(),
        ])
    });
    c.case("a collection that holds itself", || {
        let (a, l) = (ArrayList::new::<V>(), LinkedList::<V>::new());
        a.add(jvm::v(&a));
        l.add(jvm::v(&l));
        let (b, c) = (ArrayList::from(&a), LinkedList::from(&a));
        let as_list: List<V> = c.clone().into();
        let m = HashMap::new::<V, V>();
        m.put(jvm::v("self"), jvm::v(&m));
        let copy = HashMap::from(&m);
        let text = row([
            &a.equals(&a),
            &a.equals(&b),
            &b.equals(&a),
            &as_list.equals(&a),
            &a.equals(&as_list),
            &l.equals(&l),
            &a.contains(&jvm::v(&a)),
            &a.index_of(&jvm::v(&b)),
            &c.contains(&jvm::v(&b)),
            &m.equals(&m),
            &copy.equals(&m),
            &m.contains_value(&jvm::v(&m)),
        ]);
        text + &row([
            &a.remove(&jvm::v(&a)),
            &a.to_jstring(),
            &l.remove(&jvm::v(&l)),
            &l.to_jstring(),
        ])
    });
    c.case("a null that an Object holds", || {
        // What a careless conversion makes of a `null` of the type `Object`.
        let (x, there) = (Some(jvm::v(&None::<JString>)), Some(jvm::v("a")));
        let a: List<Option<V>> = ArrayList::new();
        a.add(x.clone());
        a.add(there.clone());
        let m: Map<Option<V>, Option<V>> = HashMap::new();
        m.put(x.clone(), x.clone());
        let other = arrays::as_list(&jvm::Array::of([None, there.clone()]));
        let text = row([
            &a.contains(&None),
            &a.contains(&x),
            &a.index_of(&x),
            &a.equals(&other),
            &x.same(&None),
            &there.same(&None),
            &objects::is_null(&x),
            &objects::non_null(&x),
            &objects::is_null(&there),
            &objects::equals(&x, &None),
            &objects::hash_code(&x),
            &objects::to_string(&x),
            &objects::to_string_or(&x, "other"),
            &objects::require_non_null_else(x.clone(), jvm::v("else")).to_jstring(),
        ]);
        let text = text
            + &res(objects::require_non_null(x.clone()).map(|x| x.to_jstring()))
            + &res(objects::require_non_null_message(x.clone(), "a name").map(|x| x.to_jstring()))
            + &res(objects::require_non_null(there.clone()).map(|x| x.to_jstring()))
            + &call(|| Ok(ArrayDeque::new().add(x.clone())))
            + &call(|| Ok(PriorityQueue::new().add(x.clone())));
        let of_x = Optional::of_nullable(x.clone());
        let text =
            text + &row([
                &of_x.is_present(),
                &Optional::of_nullable(there.clone()).is_present(),
                &of_x.to_jstring(),
            ]) + &call(|| Ok(List::of([x.clone()]).size()));
        let shown = |x: Option<Option<V>>| x.flatten().to_jstring();
        text + &row([
            &m.to_jstring(),
            &m.contains_key(&None),
            &shown(m.get(&x)),
            &m.contains_value(&None),
            &m.get_or_default(&x, Some(jvm::v(&5))).to_jstring(),
            &shown(m.put_if_absent(x.clone(), Some(jvm::v(&1)))),
            &m.to_jstring(),
            &a.remove(&x),
            &a.to_jstring(),
            &Optional::of(jvm::v("a"))
                .map::<V, _>(|_| Ok(V::Null))
                .or_throw()
                .to_jstring(),
        ]) + &call(|| Ok(Optional::of(V::Null).to_jstring()))
    });
    c.report();
}

// ------------------------------------------- what a collection asks for

thread_local! {
    static LOG: RefCell<String> = const { RefCell::new(String::new()) };
    static CHANGE: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

fn log(text: String) {
    LOG.with_borrow_mut(|log| *log += &text);
    let change = CHANGE.take();
    if let Some(change) = change {
        change();
    }
}

/// Equal by the letter, in any case. The hash code is not.
#[derive(Clone)]
struct Asked(Rc<str>);

impl Object for Asked {
    fn class_name(&self) -> &str {
        "JvmHeld$Asked"
    }

    fn equals(&self, other: &Asked) -> bool {
        log(format!("{}={} ", self.0, other.0));
        self.0.eq_ignore_ascii_case(&other.0)
    }

    fn hash_code(&self) -> i32 {
        log(format!("#{} ", self.0));
        self.0.as_bytes()[0].into()
    }

    fn to_jstring(&self) -> JString {
        (&*self.0).into()
    }

    fn same(&self, other: &Asked) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn asks(&self) -> bool {
        true
    }
}

fn asks<T: Show>(body: impl FnOnce() -> T) -> String {
    LOG.take();
    call(|| Ok(body())) + "{" + &LOG.take() + "}"
}

fn letters(names: &str) -> Vec<Asked> {
    let letters = names.chars();
    letters.map(|c| Asked(c.to_string().into())).collect()
}

fn kinds(elements: &[Asked]) -> Vec<List<Asked>> {
    kinds_with(elements, Asked("z".into()))
}

/// The same lists as those of [`kinds`] for a program that has them as
/// `List<Object>`: another Rust type, and one type in Java.
fn any_kinds(elements: &[Asked]) -> Vec<List<V>> {
    let elements: Vec<V> = elements.iter().map(jvm::v).collect();
    kinds_with(&elements, jvm::v(&Asked("z".into())))
}

fn kinds_with<T: Object>(elements: &[T], past: T) -> Vec<List<T>> {
    let all = arrays::as_list(&jvm::Array::of(elements.to_vec()));
    let (more, back) = (ArrayList::from(&all), ArrayList::from(&all));
    more.add(past);
    collections::reverse(&back);
    let stack = Stack::new();
    stack.add_all(&all);
    let n = elements.len() as i32;
    let part = |list: &List<T>| list.sub_list(0, n).or_throw();
    vec![
        ArrayList::from(&all),
        LinkedList::from(&all).into(),
        stack.into(),
        all.clone(),
        List::of(elements.to_vec()),
        part(&more),
        collections::unmodifiable_list(&ArrayList::from(&all)),
        part(&List::copy_of(&more)),
        back.reversed(),
        part(&LinkedList::from(&more)),
        collections::unmodifiable_list(&LinkedList::from(&all)),
    ]
}

/// Which of two values that are equal is asked. The text is what JDK 25 prints
/// for the same calls.
#[test]
fn a_map_asks_its_values_as_in_the_jdk() {
    let x = letters("aA");
    let (a, b) = (&x[0], &x[1]);
    let entry = |value: &Asked| Map::entry(JString::from("k"), value.clone());
    let mut text = String::new();
    let mut tell = |what: &str, answer: &dyn Fn() -> bool| {
        LOG.take();
        let answer = answer();
        text += format!("{what}:{answer} {}", LOG.take()).trim_end();
        text += "\n";
    };
    let made: [(&str, Map<JString, Asked>); 2] =
        [("hash", HashMap::new()), ("tree", TreeMap::new().into())];
    for (what, map) in made {
        let k = || JString::from("k");
        let put = || map.put(k(), a.clone());
        put();
        let mut tell =
            |call: &str, answer: &dyn Fn() -> bool| tell(&format!("{what} {call}"), answer);
        tell("value", &|| map.contains_value(b));
        tell("same value", &|| map.contains_value(a));
        tell("values", &|| map.values().contains(b));
        tell("entry", &|| map.entry_set().contains(&entry(b)));
        tell("same entry", &|| map.entry_set().contains(&entry(a)));
        tell("remove", &|| map.entry_set().remove(&entry(b)));
        put();
        tell("remove same", &|| map.entry_set().remove(&entry(a)));
        put();
        tell("remove value", &|| map.values().remove(b));
        put();
        tell("entries", &|| {
            map.entry_set()
                .iterator()
                .next()
                .or_throw()
                .equals(&entry(b))
        });
    }
    let fixed = Map::of([(JString::from("k"), a.clone())]);
    tell("fixed value", &|| fixed.contains_value(b));
    tell("fixed same value", &|| fixed.contains_value(a));
    tell("fixed entry", &|| fixed.entry_set().contains(&entry(b)));
    assert_eq!(
        text,
        "\
hash value:true A=a\n\
hash same value:true\n\
hash values:true A=a\n\
hash entry:true a=A\n\
hash same entry:true\n\
hash remove:true A=a\n\
hash remove same:true\n\
hash remove value:true A=a\n\
hash entries:true a=A\n\
tree value:true A=a\n\
tree same value:true a=a\n\
tree values:true A=a\n\
tree entry:true a=A\n\
tree same entry:true a=a\n\
tree remove:true a=A\n\
tree remove same:true a=a\n\
tree remove value:true a=A\n\
tree entries:true a=A\n\
fixed value:true A=a\n\
fixed same value:true a=a\n\
fixed entry:true A=a\n\
"
    );
}

/// A record: a value, so `same` is what the trait gives it.
#[derive(Clone)]
struct Tree {
    n: i32,
    kids: List<Tree>,
}

thread_local! {
    static CALLS: Cell<i32> = const { Cell::new(0) };
}

impl Object for Tree {
    fn class_name(&self) -> &str {
        "JvmHeld$Tree"
    }

    fn equals(&self, other: &Tree) -> bool {
        CALLS.set(CALLS.get() + 1);
        self.n == other.n && self.kids.equals(&other.kids)
    }

    fn hash_code(&self) -> i32 {
        7
    }

    fn to_jstring(&self) -> JString {
        unreachable!()
    }
}

/// Trees that differ in the last leaf only.
fn tree(kind: usize, depth: i32, leaf: i32) -> Tree {
    let single = |n| Tree {
        n,
        kids: List::of([]),
    };
    if depth == 0 {
        return single(leaf);
    }
    let kids = List::of([single(5), single(6), tree(kind, depth - 1, leaf)]);
    let more = ArrayList::from(&kids);
    more.add(single(9));
    let kids = match kind {
        0 => ArrayList::from(&kids),
        1 => LinkedList::from(&kids).into(),
        2 => kids,
        3 => more.sub_list(0, 3).or_throw(),
        _ => List::copy_of(&more).sub_list(0, 3).or_throw(),
    };
    Tree { n: 0, kids }
}

fn records() -> String {
    let mut text = String::new();
    for kind in 0..5 {
        let tree = |depth, leaf| tree(kind, depth, leaf);
        let (one, two, leaf) = (tree(12, 1), tree(12, 2), tree(1, 3));
        let (set, map) = (HashSet::new(), LinkedHashMap::new());
        let ring = ArrayDeque::new();
        ring.add(one.clone());
        let single = arrays::as_list(&jvm::Array::of([one.clone()]));
        let mut asks = |got: &dyn Fn() -> String| {
            CALLS.set(0);
            text += &format!("={} {} ", got(), CALLS.get());
        };
        asks(&|| one.equals(&two).show());
        asks(&|| one.equals(&tree(12, 1)).show());
        asks(&|| one.kids.equals(&two.kids).show());
        asks(&|| one.kids.contains(&two).show());
        asks(&|| two.kids.index_of(&leaf).show());
        asks(&|| two.kids.last_index_of(&leaf).show());
        asks(&|| set.add(one.clone()).show());
        asks(&|| set.add(two.clone()).show());
        asks(&|| set.add(leaf.clone()).show());
        asks(&|| set.contains(&tree(12, 4)).show());
        asks(&|| set.contains(&tree(12, 2)).show());
        asks(&|| set.remove(&tree(2, 2)).show());
        asks(&|| map.put(one.clone(), 1).show());
        asks(&|| map.put(two.clone(), 2).show());
        asks(&|| map.get(&leaf).show());
        asks(&|| map.put(tree(12, 2), 3).show());
        asks(&|| map.contains_key(&two.kids.at(2)).show());
        asks(&|| objects::equals(&one, &two).show());
        asks(&|| single.contains(&two).show());
        let copies = |n| collections::n_copies(n, one.clone()).or_throw();
        asks(&|| copies(3).contains(&two).show());
        asks(&|| copies(3).index_of(&tree(12, 1)).show());
        asks(&|| copies(3).last_index_of(&tree(12, 1)).show());
        asks(&|| copies(3).last_index_of(&two).show());
        asks(&|| copies(0).last_index_of(&two).show());
        asks(&|| ring.contains(&two).show());
    }
    text
}

#[test]
fn a_collection_asks_its_elements_as_in_the_jdk() {
    let mut c = Cases::of(ASKED_CASES);
    let x = letters("aAbB");
    let one = |i: usize| x[i].clone();
    c.case("what a small set or map asks", || {
        let mut text = asks(|| Set::of([one(0)]).to_jstring())
            + &asks(|| Set::of([one(0), one(2)]).size())
            + &asks(|| Set::of([one(0), one(1)]).size())
            + &asks(|| Set::of([one(0), one(0)]).size())
            + &asks(|| Map::of([(one(0), 1)]).to_jstring())
            + &asks(|| collections::singleton_map(one(0), 1).to_jstring());
        for set in [
            Set::of([one(0)]),
            Set::of([one(0), one(2)]),
            collections::singleton(one(0)),
            Set::of([]),
            collections::empty_set(),
        ] {
            for y in &x {
                text += &asks(|| set.contains(y));
            }
        }
        for map in [
            Map::of([(one(0), 1)]),
            collections::singleton_map(one(0), 1),
            Map::of([]),
            collections::empty_map(),
        ] {
            for y in &x {
                text += &asks(|| map.get(y));
                text += &asks(|| map.contains_key(y));
                text += &asks(|| map.get_or_default(y, 9));
                text += &asks(|| map.key_set().contains(y));
            }
        }
        text
    });
    c.case("what a map without entries asks", || {
        let mut text = String::new();
        for i in 0..4 {
            let m = match i % 2 {
                0 => HashMap::new(),
                _ => LinkedHashMap::new(),
            };
            if i > 1 {
                m.put(one(2), 1);
                m.clear();
            }
            text += &asks(|| m.get(&x[0]));
            text += &asks(|| m.contains_key(&x[0]));
            text += &asks(|| m.get_or_default(&x[0], 1));
            text += &asks(|| m.replace(one(0), 1));
            text += &asks(|| m.compute_if_present(one(0), |_, v| Ok(Some(v))).or_throw());
            text += &asks(|| m.remove(&x[0]));
            text += &asks(|| m.key_set().contains(&x[0]));
            text += &asks(|| m.put(one(0), 1));
            text += &asks(|| m.get(&x[0]));
        }
        text + &asks(|| HashSet::new().contains(&x[0])) + &asks(|| HashSet::new().remove(&x[0]))
    });
    c.case("the order of a + b", || {
        let (l, text) = (ArrayList::new::<i32>(), StringBuilder::from_text("a"));
        let more = || {
            l.add(l.size());
            text.append("b");
            l.size()
        };
        let mut all = jvm::concat!(l, " ", more(), l, more(), text);
        all = jvm::concat!(all, "|", text, more(), text, "|");
        let bad = |x: &str| Err::<i32, _>(jvm::Throwable::new("java.lang.Error", x));
        let failed = call(|| Ok(jvm::concat!("", more(), bad("no")?, more()).show()));
        all = jvm::concat!(all, failed, l, "|");
        // `s += text + more() + text`.
        let mut s = JString::from("s");
        s = jvm::concat!(s, jvm::concat!(text, more(), text));
        s = jvm::concat!(s, text.append("c"), "-", text.append("d"));
        jvm::concat!(all, s).to_string()
    });
    c.case("a + b with a method value()", || {
        let (token, price) = (Token(s("num"), s("42")), Price(3));
        let (label, counter) = (Label, Counter(Rc::new(Cell::new(5))));
        let (of_token, of_label) = (token.value(), label.value());
        let mut all = jvm::concat!(
            "tok ",
            token,
            price,
            label,
            counter,
            of_token,
            price.value()
        );
        all = jvm::concat!(all, of_label, counter.value());
        all = jvm::concat!(all, token);
        all = jvm::concat!(all, price);
        let text = StringBuilder::new();
        text.append(&label).append(&counter);
        jvm::concat!(all, text, List::of([token]), Optional::of(price)).to_string()
    });
    c.case("printf and hash with a method value()", || {
        let (token, price) = (Token(s("num"), s("42")), Price(3));
        let counter = || Counter(Rc::new(Cell::new(5)));
        let text = jvm::format!(
            "%s|%s|%s|%5s|%d",
            token,
            price,
            Label,
            counter(),
            price.value()
        );
        let hash = jvm::hash!(Label, counter());
        jvm::concat!(text.unwrap(), hash, objects::to_string(&price)).to_string()
    });
    c.case("how often a record is asked", records);
    for kind in 0..11 {
        c.case(&format!("what equals of list {kind} asks"), || {
            let (mut text, mut held) = (String::new(), String::new());
            let own = letters("abc");
            let list = &kinds(&own)[kind];
            let object = jvm::v(list);
            for others in ["", "ABC", "ABCD", "AB", "AX"] {
                let others = match others {
                    "" => own.clone(),
                    others => letters(others),
                };
                for other in kinds(&others) {
                    LOG.take();
                    let equal = list.equals(&other);
                    text += &format!("{equal}{} ", LOG.take().len() / 4);
                }
                for other in any_kinds(&others) {
                    let other = jvm::v(&other);
                    LOG.take();
                    let equal = object.equals(&other);
                    held += &format!("{equal}{} ", LOG.take().len() / 4);
                }
            }
            assert_eq!(held, text, "list {kind} as an Object, of another type");
            text + &asks(|| list.equals(list))
                + &asks(|| list.hash_code())
                + &asks(|| list.contains(&own[1]))
                + &asks(|| list.last_index_of(&own[1]))
        });
    }
    c.case("what isEmpty of a part of a tree compares", || {
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let by = Comparator::new(move |a: i32, b: i32| {
            count.set(count.get() + 1);
            Ok(a.cmp(&b) as i32)
        });
        let (m, s) = (TreeMap::with_comparator(&by), TreeSet::with_comparator(&by));
        for i in 0..100 {
            m.put(i, i);
        }
        s.add_all(&m.key_set());
        let parts: [Collection<i32>; 16] = [
            s.clone().into(),
            s.head_set(&50).into(),
            s.tail_set(&50).into(),
            s.sub_set(&10, &20).or_throw().into(),
            s.head_set(&0).into(),
            s.tail_set(&100).into(),
            s.sub_set_between(&10, false, &11, false).or_throw().into(),
            s.descending_set().into(),
            s.descending_set().tail_set(&50).into(),
            m.key_set().into(),
            m.head_map(&50).key_set().into(),
            m.tail_map(&50).key_set().into(),
            m.tail_map(&100).key_set().into(),
            m.tail_map(&50).values(),
            m.descending_map()
                .head_map_to(&50, true)
                .navigable_key_set()
                .into(),
            TreeSet::new().tail_set(&1).into(),
        ];
        let mut text = String::new();
        for part in parts {
            calls.set(0);
            text += &format!("{}{} ", part.is_empty(), calls.get());
        }
        calls.set(0);
        text += &format!("{}{}", m.tail_map(&50).entry_set().is_empty(), calls.get());
        text + &format!("{}{}", m.tail_map(&50).is_empty(), calls.get())
    });
    c.report();
}

/// What the runtime stops with, and nothing else.
pub(super) fn stopped<T>(body: impl FnOnce() -> T) -> Option<String> {
    let body = std::panic::AssertUnwindSafe(|| _ = body());
    let stop = std::panic::catch_unwind(body).err()?;
    let message = stop.downcast_ref::<String>()?;
    let what = message.strip_suffix(" is outside rustport's JVM runtime")?;
    Some(what.to_string())
}

#[test]
fn an_element_changes_what_asks_it_as_in_the_jdk() {
    let mut c = Cases::of(ASKED_CHANGES);
    for (kind, of) in [0, 1, 2, 5, 9].into_iter().enumerate() {
        let changes = |held: bool| {
            let mut text = String::new();
            for (how, op) in (0..27).map(|i| (i / 9, i % 9)) {
                let list = kinds(&letters("abc"))[of].clone();
                let other = ArrayList::from(&List::of(letters("ABC")));
                let (first, last) = (other.at(0), other.at(2));
                let any = ArrayList::from(&List::of([0, 1, 2].map(|i| jvm::v(&other.at(i)))));
                let object = jvm::v(&list);
                let only = List::of([last.clone()]);
                let changed = list.clone();
                CHANGE.set(Some(Rc::new(move || match how {
                    0 => _ = changed.add(Asked("e".into())),
                    1 => _ = changed.remove_at(changed.size() - 1).or_throw(),
                    _ => changed.clear(),
                })));
                let mut got = String::new();
                let stop = stopped(|| {
                    got = call(|| {
                        Ok(match op {
                            0 if held => object.equals(&jvm::v(&any)).show(),
                            8 if held => object.equals(&jvm::v(&LinkedList::from(&any))).show(),
                            0 => list.equals(&other).show(),
                            1 => list.contains(&last).show(),
                            2 => list.index_of(&last).show(),
                            3 => list.last_index_of(&first).show(),
                            4 => list.remove_all(&only).show(),
                            5 => list.retain_all(&only).show(),
                            6 => list.remove(&last).show(),
                            7 => list.hash_code().show(),
                            _ => list.equals(&LinkedList::from(&other).into()).show(),
                        })
                    });
                });
                CHANGE.take();
                text += &match stop {
                    Some(_) => "stop ".to_string(),
                    None => got + &call(|| Ok(list.to_jstring())) + " ",
                };
            }
            text
        };
        c.case(&format!("an element that changes list {kind}"), || {
            let text = changes(false);
            assert_eq!(changes(true), text, "list {kind} as an Object");
            text
        });
    }
    c.report();
}

#[test]
fn what_an_object_or_an_element_makes_unknown_stops() {
    let stop = |body: &dyn Fn()| stopped(body).unwrap_or_else(|| "no stop".to_string());
    let strings = jvm::v(&list([s("a")]));
    let cast =
        "a java.util.ArrayList held as an Object and asked for as a List of another Rust type";
    assert_eq!(stop(&|| _ = strings.downcast::<List<V>>()), cast);
    // Another kind has an answer.
    assert!(strings.downcast::<Set<V>>().is_none() && strings.downcast::<Deque<V>>().is_none());
    assert!(V::Null.downcast::<List<V>>().is_none());
    let queue = jvm::v(&linked([1]));
    assert!(stop(&|| _ = queue.downcast::<Deque<i32>>()).contains("asked for as a Deque"));
    let map = jvm::v(&with(HashMap::new(), s("a"), 1));
    assert!(stop(&|| _ = map.downcast::<Map<V, V>>()).contains("asked for as a Map"));
    let (sorted, tree) = (TreeMap::new(), TreeSet::new());
    sorted.put(s("a"), 1);
    tree.add(s("a"));
    let any = jvm::v(&hashed([jvm::v("a")]));
    let unknown = "equals of a java.util.TreeSet and one of another type";
    assert_eq!(stop(&|| _ = jvm::v(&tree).equals(&any)), unknown);
    let any = jvm::v(&with(HashMap::new::<V, V>(), jvm::v("a"), jvm::v(&1)));
    let unknown = "equals of a java.util.TreeMap and one of another type";
    assert_eq!(stop(&|| _ = any.equals(&jvm::v(&sorted))), unknown);

    // An `equals` that empties what asks it, and one that throws then.
    for throws in [false, true] {
        let clear = |body: Rc<dyn Fn()>| {
            CHANGE.set(Some(Rc::new(move || {
                body();
                if throws {
                    jvm::throw(jvm::Throwable::without_message("java.lang.Error"));
                }
            })));
        };
        let other = List::of(letters("B"));
        for keep in [false, true] {
            let list = ArrayList::from(&List::of(letters("abc")));
            let same = list.clone();
            clear(Rc::new(move || same.clear()));
            let body = || match keep {
                true => list.retain_all(&other),
                false => list.remove_all(&other),
            };
            let what = "an equals that changes the list which asks it";
            assert_eq!(stop(&|| _ = body()), what);
        }
    }
    let what = |of: &str| format!("an equals that changes the {of} which asks it");
    let by = Comparator::comparing(|x: Asked| Ok(x.to_jstring()));
    let queue = PriorityQueue::with_comparator(&by);
    queue.add_all(&List::of(letters("ab")));
    let same = queue.clone();
    CHANGE.set(Some(Rc::new(move || same.clear())));
    assert_eq!(stop(&|| _ = queue.remove(&letters("A")[0])), what("queue"));
    for map in [HashMap::new(), TreeMap::new().into()] {
        map.put(1, letters("a")[0].clone());
        let same = map.clone();
        CHANGE.set(Some(Rc::new(move || same.clear())));
        let entry = jvm::Map::of([(1, letters("A")[0].clone())]);
        let entry = entry.entry_set().iterator().next().or_throw();
        assert_eq!(stop(&|| _ = map.entry_set().remove(&entry)), what("map"));
    }
    // `addAll(i, c)` where reading `c` makes the list shorter.
    let (list, armed) = (
        ArrayList::from(&List::of([1, 2, 3])),
        Rc::new(Cell::new(false)),
    );
    let (same, now) = (list.clone(), armed.clone());
    let part = TreeSet::with_comparator(&Comparator::new(move |a: i32, b: i32| {
        if now.take() {
            same.clear();
        }
        Ok(a.cmp(&b) as i32)
    }));
    part.add_all(&List::of([4, 5, 6]));
    let part = part.tail_set(&5);
    armed.set(true);
    let what = "a collection that changes the list it is added to";
    assert_eq!(stop(&|| _ = list.add_all_at(2, &part)), what);
    assert!(list.add_all_at(0, &part).or_throw());
    assert_eq!(list.to_jstring().to_string(), "[5, 6]");
}

#[test]
fn a_part_of_a_part_is_let_go_without_the_stack() {
    let list = ArrayList::from(&collections::n_copies(3, 7).or_throw());
    let mut part = list.sub_list(0, 3).or_throw();
    for _ in 0..400_000 {
        part = part.sub_list(0, 3).or_throw();
    }
    part.set(1, 8).or_throw();
    assert_eq!(part.to_jstring().to_string(), "[7, 8, 7]");
    drop(part);
    assert_eq!(list.to_jstring().to_string(), "[7, 8, 7]");
}
