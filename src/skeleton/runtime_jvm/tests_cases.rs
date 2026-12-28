//! The small programs of `JvmCases.java`: an exception in the middle of a
//! call, a callback that changes what called it, what cannot be changed, and
//! `null`. Then the ends of a program, which a test runs itself again for.

use std::cell::Cell;
use std::rc::Rc;

use super::super::{Cases, Show, jvm, res};
use super::{
    CHANGED_CASES, FIXED_CASES, NULL_CASES, OBJECT_CASES, ORDER_CASES, THROWN_CASES, call,
    illegal_state, quiet,
};
use jvm::{
    Array, ArrayDeque, ArrayList, Collection, Comparator, Entry, Enum, EnumMap, EnumSet, HashMap,
    HashSet, JString, LinkedHashMap, LinkedHashSet, LinkedList, List, Map, Object, Optional,
    OrThrow, PriorityQueue, Random, Set, SimpleEntry, Stack, StringBuilder, Throwable,
    ToCollection, TreeMap, TreeSet, V, arrays, collections, enums, objects,
};

/// The text of what a program shows after a call.
trait Shown {
    fn shown(&self) -> String;
}

impl<T: Object> Shown for T {
    fn shown(&self) -> String {
        self.to_jstring().to_string()
    }
}

/// What the call gave, then what is in the collections.
fn then<T: Show>(body: impl FnOnce() -> Result<T, Throwable>, after: &[&dyn Shown]) -> String {
    let mut text = call(body);
    for x in after {
        text = text + " " + &x.shown();
    }
    text
}

/// A result that is shown by its text.
fn shown<T: Object>(x: Result<T, Throwable>) -> Result<JString, Throwable> {
    Ok(x?.to_jstring())
}

fn unit(x: Result<(), Throwable>) -> Result<String, Throwable> {
    x.map(|()| String::new())
}

// ------------------------------------------------ exceptions of the program

/// The natural order, which throws at one of its calls.
fn failing(call: i32) -> Comparator<i32> {
    let left = Cell::new(call);
    Comparator::new(move |a: i32, b: i32| {
        left.set(left.get() - 1);
        if left.get() == 0 {
            return Err(illegal_state(&format!("compare {a} {b}")));
        }
        Ok(a.cmp(&b) as i32)
    })
}

/// `bad`: 1 for a `hashCode` that throws, 2 for `equals`, 3 for `toString`.
#[derive(Clone, Copy)]
struct Key {
    n: i32,
    bad: i32,
}

fn key(n: i32, bad: i32) -> Key {
    Key { n, bad }
}

impl Object for Key {
    fn class_name(&self) -> &str {
        "JvmCases$Key"
    }

    fn equals(&self, other: &Key) -> bool {
        if self.bad == 2 {
            jvm::throw(illegal_state("equals"));
        }
        self.n == other.n
    }

    fn hash_code(&self) -> i32 {
        if self.bad == 1 {
            jvm::throw(illegal_state("hashCode"));
        }
        self.n % 4
    }

    fn to_jstring(&self) -> JString {
        if self.bad == 3 {
            jvm::throw(illegal_state("toString"));
        }
        format!("k{}", self.n).into()
    }
}

fn keys(m: Map<Key, i32>) -> Map<Key, i32> {
    for i in 1..6 {
        m.put(key(i, 0), i);
    }
    m
}

#[test]
fn an_exception_leaves_a_collection_as_in_the_jdk() {
    let mut c = Cases::of(THROWN_CASES);
    for n in 1..9 {
        c.case(&format!("a comparator that throws at call {n}"), || {
            let a = ArrayList::from(&List::of([5, 3, 4, 1, 2]));
            let (b, c) = (LinkedList::from(&a), Stack::new());
            c.add_all(&a);
            let (d, e) = (a.to_array(), ArrayList::from(&a));
            then(|| quiet(|| a.sort(&failing(n))), &[&a])
                + &then(|| quiet(|| b.sort(&failing(n))), &[&b])
                + &then(|| quiet(|| c.sort(&failing(n))), &[&c])
                + &then(|| quiet(|| arrays::sort_with(&d, &failing(n))), &[])
                + " "
                + &arrays::to_string(&d).to_string()
                + &then(
                    || {
                        e.sub_list(1, 5)?.sort(&failing(n));
                        Ok("")
                    },
                    &[&e],
                )
        });
    }
    for n in [20, 90, 130] {
        let name = format!("a comparator that throws in a long list at call {n}");
        c.case(&name, || {
            let a = ArrayList::new();
            for i in 0..40 {
                a.add(i * 7 % 40);
            }
            let got = then(|| quiet(|| a.sort(&failing(n))), &[&a]);
            a.sort_natural();
            format!("{got}{}{}", a.at(0), a.at(39))
        });
    }
    for (how, name) in [(1, "hashCode"), (2, "equals")] {
        c.case(&format!("a key whose {name} throws"), || {
            let (a, b) = (keys(HashMap::new()), keys(LinkedHashMap::new()));
            let c = HashSet::from(&a.key_set());
            let k = key(9, how);
            then(|| Ok(a.put(k, 0)), &[&a])
                + &then(|| Ok(b.put(k, 0)), &[&b])
                + &then(|| Ok(c.add(k)), &[&c])
                + &then(|| Ok(a.get(&k)), &[])
                + &then(|| Ok(a.remove(&k)), &[&a.size()])
                + &then(|| a.merge(k, 1, |x, y| Ok(x + y)), &[&a])
                + &then(|| a.compute_if_absent(k, |_| Ok(1)), &[&a])
                + &then(|| Ok(ArrayList::from(&c).contains(&k)), &[])
                + &then(|| Ok(a.put(key(9, 0), 9)), &[&a])
        });
    }
    c.case("an element whose toString throws", || {
        let a = ArrayList::from(&List::of([key(1, 0), key(2, 3)]));
        let m = HashMap::from(&Map::of([(key(2, 3), 1)]));
        let got = call(|| Ok(a.to_jstring())) + &call(|| Ok(m.to_jstring()));
        a.remove_at(1).or_throw();
        got + &a.shown()
    });
    c.case("a key that throws in a tree", || {
        let m = TreeMap::with_comparator(&failing(8));
        [4, 2, 6, 1, 3, 5]
            .map(|i| then(|| Ok(m.put(i, i)), &[&m]))
            .concat()
    });
    c.case("a callback that throws", || {
        let a = ArrayList::from(&List::of([1, 2, 3, 4, 5]));
        let m = HashMap::from(&Map::of([(1, 1)]));
        let t = TreeMap::from(&Map::of([(1, 1)]));
        let bad = |x: i32| match x {
            3 => Err(illegal_state("callback")),
            _ => Ok(x * 10),
        };
        then(|| a.remove_if(|x| Ok(bad(x)? < 30)), &[&a])
            + &then(|| unit(a.replace_all(bad)), &[&a])
            + &then(|| m.compute_if_absent(3, bad), &[&m])
            + &then(|| t.compute_if_absent(3, bad), &[&t])
            + &then(|| m.merge(1, 3, |_, y| bad(y)), &[&m])
            + &then(|| t.compute(1, |_, _| bad(3)), &[&t])
    });
    c.report();
}

// ------------------------------ callbacks that change what called them

fn fib(memo: &Map<i32, i32>, n: i32) -> Result<i32, Throwable> {
    if n < 2 {
        return Ok(n);
    }
    memo.compute_if_absent(n, |k| Ok(fib(memo, k - 1)? + fib(memo, k - 2)?))
}

/// A loop over `c` that calls the action at the element `x`.
fn walk(c: &Collection<i32>, x: i32, action: impl Fn()) -> String {
    let seen = ArrayList::new();
    let body = || {
        for y in c {
            seen.add(y);
            if y == x {
                action();
            }
        }
        Ok("")
    };
    then(body, &[&seen, c])
}

type Make = fn(&Collection<i32>) -> Collection<i32>;

#[test]
fn a_callback_may_change_what_called_it() {
    let mut c = Cases::of(CHANGED_CASES);
    let makers: [Make; 7] = [
        |c| ArrayList::from(c).to_collection(),
        |c| LinkedList::from(c).to_collection(),
        |c| ArrayDeque::from(c).to_collection(),
        |c| HashSet::from(c).to_collection(),
        |c| LinkedHashSet::from(c).to_collection(),
        |c| TreeSet::from(c).to_collection(),
        |c| PriorityQueue::from(c).to_collection(),
    ];
    for (i, make) in makers.iter().enumerate() {
        let four = List::of([1, 2, 3, 4]).to_collection();
        c.case(&format!("a loop that changes collection {i}"), || {
            let mut text = String::new();
            for x in 1..5 {
                let c = make(&four);
                let (d, e, f) = (make(&c), make(&c), make(&c));
                text += &walk(&c, x, || _ = c.remove(&x));
                text += &walk(&d, x, || _ = d.add(9));
                text += &walk(&e, x, || _ = e.remove(&1));
                text += &walk(&f, x, || f.clear());
            }
            text
        });
        c.case(&format!("callbacks that change collection {i}"), || {
            let c = make(&four);
            let (d, e) = (make(&c), make(&c));
            let add = |x| {
                if x == 2 {
                    c.add(9);
                }
                Ok(())
            };
            let test = |x| {
                if x == 2 {
                    d.add(9);
                }
                Ok(x == 1)
            };
            then(|| unit(c.for_each(add)), &[&c])
                + &then(|| d.remove_if(test), &[&d])
                + &then(|| Ok(e.retain_all(&e)), &[&e])
        });
    }
    let maps: [fn() -> Map<i32, i32>; 3] = [HashMap::new, LinkedHashMap::new, || {
        (*TreeMap::new()).clone()
    }];
    for (i, make) in maps.iter().enumerate() {
        c.case(&format!("callbacks that change map {i}"), || {
            let m = make();
            m.put(1, 10);
            m.put(2, 20);
            let mut text = then(|| fib(&make(), 3), &[]) + &then(|| fib(&make(), 30), &[]);
            let put = |_| Ok(m.put(3, 5));
            text += &then(|| m.compute_if_absent_or_null(3, put), &[&m]);
            let sum = |_| Ok(objects::require_non_null(m.get(&1))? + m.size());
            text += &then(|| m.compute_if_absent(4, sum), &[&m]);
            text += &then(|| m.merge(1, 1, |_, _| Ok(m.remove(&2))), &[&m]);
            text += &then(|| m.compute(1, |_, _| Ok(m.put(1, 7))), &[&m]);
            let clear = |_, _| {
                m.clear();
                Ok(8)
            };
            text += &then(|| m.compute_if_present(1, clear), &[&m]);
            m.put_all(&Map::of([(1, 1)]));
            m.put(2, 2);
            let more = |k, v| {
                m.put(k, v + 1);
                Ok(())
            };
            text += &then(|| unit(m.for_each(more)), &[&m]);
            let new = |k, v| {
                if k < 3 {
                    m.put(k + 5, v);
                }
                Ok(())
            };
            text += &then(|| unit(m.for_each(new)), &[&m]);
            let remove = |k, v| match k {
                1 => objects::require_non_null(m.remove(&2)),
                _ => Ok(v),
            };
            text += &then(|| unit(m.replace_all(remove)), &[&m]);
            let remove = |k| {
                m.remove(&k);
                Ok(())
            };
            text + &then(|| unit(m.key_set().for_each(remove)), &[&m])
        });
    }
    c.case("a sublist after its list changed", || {
        let a = ArrayList::from(&List::of([1, 2, 3, 4]));
        let part = a.sub_list(1, 3).or_throw();
        part.add(9);
        let got = a.shown() + &part.shown();
        a.add(5);
        got + &then(|| Ok(part.size()), &[])
            + &then(|| part.get(0), &[])
            + &then(|| quiet(|| part.clear()), &[])
            + &a.shown()
    });
    c.case("an iterator that gives an element late", || {
        let q = PriorityQueue::from(&List::of([0, 10, 1, 11, 12, 2, 3]));
        let it = q.iterator();
        let mut text = String::new();
        while it.has_next() {
            let x = it.next().or_throw();
            text += &format!("{x} ");
            if x == 11 {
                it.remove().or_throw();
            }
        }
        text + &q.shown() + &then(|| it.next(), &[]) + &then(|| unit(it.remove()), &[&q])
    });
    c.case("an iterator out of turn", || {
        let a = ArrayList::from(&List::of([1, 2]));
        let it = a.iterator();
        then(|| unit(it.remove()), &[])
            + &then(|| it.next(), &[])
            + &then(|| unit(it.remove()), &[&a])
            + &then(|| unit(it.remove()), &[])
            + &then(|| it.next(), &[])
            + &then(|| it.next(), &[])
            + &it.has_next().to_string()
    });
    c.report();
}

// ----------------------------------------------- what cannot be changed

#[test]
fn what_is_fixed_refuses_a_change() {
    let mut c = Cases::of(FIXED_CASES);
    let lists: [fn() -> List<i32>; 9] = [
        || List::of([2, 1]),
        || List::of([]),
        || List::copy_of(&ArrayList::from(&List::of([3]))),
        || collections::unmodifiable_list(&ArrayList::from(&List::of([2, 1]))),
        || arrays::as_list(&Array::of([2, 1])),
        collections::empty_list,
        || collections::singleton_list(1),
        || collections::n_copies(2, 1).or_throw(),
        || List::of([3, 2, 1]).sub_list(0, 2).or_throw(),
    ];
    for (i, make) in lists.iter().enumerate() {
        c.case(&format!("the fixed list {i}"), || {
            let c = make();
            then(|| Ok(c.add(1)), &[])
                + &then(|| unit(c.add_at(0, 1)), &[])
                + &then(|| Ok(c.add_all(&List::of([]))), &[])
                + &then(|| c.set(0, 7), &[])
                + &then(|| c.remove_at(0), &[])
                + &then(|| Ok(c.remove(&1)), &[])
                + &then(|| c.remove_if(|_| Ok(true)), &[])
                + &then(|| quiet(|| c.sort_natural()), &[])
                + &then(|| quiet(|| c.clear()), &[])
                + &then(|| unit(c.replace_all(Ok)), &[])
                + &then(|| unit(collections::swap(&c, 0, 1)), &[])
                + &then(|| Ok(c.contains(&1)), &[])
                + &c.shown()
                + &c.hash_code().to_string()
        });
    }
    c.case("the fixed maps and sets", || {
        let one = || HashMap::from(&Map::of([(1, 2)]));
        let mut text = String::new();
        for m in [
            Map::of([(1, 2)]),
            Map::of([]),
            collections::unmodifiable_map(&one()),
            collections::empty_map(),
            collections::singleton_map(1, 2),
        ] {
            text += &then(|| Ok(m.put(1, 3)), &[]);
            text += &then(|| Ok(m.remove(&1)), &[]);
            text += &then(|| Ok(m.remove(&5)), &[]);
            text += &then(|| quiet(|| m.clear()), &[]);
            text += &then(|| m.merge(1, 1, |x, y| Ok(x + y)), &[]);
            text += &then(|| Ok(m.key_set().remove(&1)), &[]);
            text += &then(|| Ok(m.get_or_default(&4, 0)), &[]);
            text += &m.shown();
        }
        for s in [
            Set::of([1]),
            Set::of([]),
            collections::unmodifiable_set(&HashSet::from(&Set::of([1]))),
            collections::empty_set(),
            collections::singleton(1),
        ] {
            text += &then(|| Ok(s.add(2)), &[]);
            text += &then(|| Ok(s.remove(&1)), &[]);
            text += &then(|| Ok(s.remove(&5)), &[]);
            text += &then(|| quiet(|| s.clear()), &[]);
            text += &s.shown();
        }
        text
    });
    c.case("the entries of maps", || {
        let m = TreeMap::from(&Map::of([(JString::from("a"), 1)]));
        let live = m.entry_set().iterator().next().or_throw();
        let copy = m.first_entry().unwrap();
        let own = Map::entry(JString::from("a"), 1);
        let simple = SimpleEntry::new(JString::from("a"), 1);
        then(|| Ok(live.set_value(5)), &[&m])
            + &then(|| Ok(copy.set_value(6)), &[])
            + &then(|| Ok(own.set_value(6)), &[])
            + &then(|| Ok(simple.set_value(6)), &[&simple])
            + &own.equals(&copy).to_string()
            + &own.equals(&live).to_string()
            + &own.hash_code().to_string()
            + &call(|| Ok(Map::of_entries([own.clone(), copy]).to_jstring()))
            + &Map::of_entries([own]).shown()
    });
    c.case("the same key or element twice", || {
        let a = JString::from("a");
        call(|| Ok(Map::of([(a.clone(), 1), (a.clone(), 2)]).to_jstring()))
            + &call(|| Ok(Set::of([1, 2, 1]).to_jstring()))
            + &call(|| Ok(Set::of([JString::from("x"), "x".into()]).to_jstring()))
    });
    c.case("one object for all that is empty", || {
        let none: List<i32> = List::of([]);
        [
            none.same(&List::of([])),
            Set::<i32>::of([]).same(&Set::copy_of(&ArrayList::new())),
            Map::<i32, i32>::of([]).same(&Map::of([])),
            collections::empty_list().same(&none),
            List::copy_of(&List::of([1])).same(&List::of([1])),
        ]
        .map(|same| same.to_string())
        .concat()
    });
    c.report();
}

// ------------------------------------------- null, and what is not there

#[test]
fn null_and_what_is_not_there_give_the_exceptions_of_the_jdk() {
    type E = Option<i32>;
    let mut c = Cases::of(NULL_CASES);
    c.case("a null where none may be", || {
        let a = ArrayList::from(&arrays::as_list(&Array::of([Some(2), None, Some(1)])));
        let m: Map<Option<JString>, E> = HashMap::new();
        let t: TreeMap<Option<JString>, i32> = TreeMap::new();
        m.put(None, Some(1));
        t.put(Some("a".into()), 1);
        let (none, first): (E, Comparator<E>) =
            (None, Comparator::nulls_first(&Comparator::natural_order()));
        call(|| Ok(List::of([Some(1), None]).to_jstring()))
            + &call(|| Ok(List::copy_of(&a).to_jstring()))
            + &call(|| Ok(Set::of([Some(1), None]).to_jstring()))
            + &call(|| Ok(Map::of([(JString::from("a"), none)]).to_jstring()))
            + &call(|| Ok(ArrayDeque::from(&a).to_jstring()))
            + &call(|| Ok(ArrayDeque::new::<E>().offer(None)))
            + &call(|| Ok(PriorityQueue::new::<E>().add(None)))
            + &call(|| Ok(TreeSet::from(&a).to_jstring()))
            + &then(|| quiet(|| a.sort_natural()), &[&a])
            + &then(|| quiet(|| a.sort(&first)), &[&a])
            + &call(|| collections::max(&a))
            + &call(|| Ok(t.get(&None)))
            + &call(|| Ok(t.put(None, 1)))
            + &m.shown()
            + &m.get(&None).shown()
            + &call(|| Ok(List::of([Some(1)]).contains(&None)))
            + &a.contains(&None).to_string()
            + &a.index_of(&None).to_string()
            + &call(|| m.merge(None, None, |x, _| Ok(x)))
            + &call(|| Ok(Map::entry(1, none).to_jstring()))
    });
    c.case("nothing there", || {
        let a: List<i32> = ArrayList::new();
        let d = ArrayDeque::new::<i32>();
        let t = TreeMap::<i32, i32>::new();
        call(|| a.get(0))
            + &call(|| a.remove_at(-1))
            + &call(|| a.iterator().next())
            + &call(|| LinkedList::<i32>::new().get_first())
            + &call(|| a.get_first())
            + &call(|| d.pop())
            + &call(|| Ok(d.poll()))
            + &call(|| Stack::<i32>::new().pop())
            + &call(|| PriorityQueue::new::<i32>().remove_head())
            + &call(|| t.first_key())
            + &call(|| Ok(t.first_entry().map(|e| e.to_jstring())))
            + &call(|| TreeSet::<i32>::new().first())
            + &call(|| collections::max(&a))
            + &call(|| Ok(Array::<i32>::new_2d(0, 0)?.length()))
            + &call(|| Ok(Array::<i32>::new_2d(2, -1)?.length()))
            + &call(|| Array::of([JString::from("a")]).get(1))
            + &call(|| shown(HashMap::new::<i32, i32>().entry_set().iterator().next()))
            + &call(|| shown(ArrayList::with_capacity::<i32>(-1)))
    });
    c.case("java.util.Objects", || {
        let (none, x): (Option<JString>, Option<JString>) = (None, Some("x".into()));
        call(|| objects::require_non_null(none.clone()))
            + &call(|| objects::require_non_null_message(none.clone(), "a name"))
            + &call(|| objects::require_non_null(x.clone()))
            + &objects::require_non_null_else(none.clone(), "else".into()).to_string()
            + &objects::to_string(&none).to_string()
            + &objects::to_string_or(&none, "other").to_string()
            + &objects::to_string_or(&x, "other").to_string()
            + &objects::is_null(&none).to_string()
            + &objects::non_null(&none).to_string()
            + &objects::equals(&none, &x).to_string()
            + &objects::equals(&none, &none).to_string()
            + &objects::hash_code(&none).to_string()
            + " "
            + &jvm::hash!(1, JString::from("a"), none, 2.5, true).to_string()
            + " "
            + &jvm::hash!().to_string()
            + &objects::compare(
                &JString::from("a"),
                &JString::from("b"),
                &Comparator::reverse_order(),
            )
            .to_string()
    });
    c.case("java.util.Optional", || {
        let some = Optional::of(5);
        let mut text = String::new();
        for o in [some.clone(), Optional::empty()] {
            text += &o.shown();
            text += &format!("{}{}", o.is_present(), o.is_empty());
            text += &call(|| o.get());
            text += &call(|| o.or_else_throw());
            text += &call(|| o.or_else_throw_with(|| Ok(illegal_state("none"))));
            text += &o.or_else(1).to_string();
            text += &o.or_else_get(|| Ok(2)).or_throw().to_string();
            text += &o.clone().into_option().shown();
            text += &o.map(|x| Ok(x + 1)).or_throw().shown();
            let none: Optional<i32> = o.map(|_| Ok(None)).or_throw();
            text += &none.shown();
            let name = |x| Ok(Optional::of(JString::from(format!("s{x}"))));
            text += &o.flat_map(name).or_throw().shown();
            text += &o.filter(|x| Ok(x > 5)).or_throw().shown();
            text += &o.filter(|x| Ok(x == 5)).or_throw().shown();
            text += &o.or(|| Ok(Optional::of(3))).or_throw().shown();
            text += &o.hash_code().to_string();
            text += &o.equals(&some).to_string();
            let seen = Cell::new(String::new());
            let present = |x| {
                seen.set(seen.take() + &format!("present{x}"));
                Ok(())
            };
            let absent = || {
                seen.set(seen.take() + "absent");
                Ok(())
            };
            o.if_present(present).or_throw();
            o.if_present_or_else(present, absent).or_throw();
            text += &seen.take();
        }
        text += &call(|| shown(objects::require_non_null(None::<i32>).map(Optional::of)));
        text += &Optional::<i32>::of_nullable(None).shown();
        text + &Optional::of_nullable(Some(7)).shown()
    });
    c.case("java.lang.Enum", || {
        let (one, two) = (Small::ONE, Small::TWO);
        let value_of = |name: &str| call(|| shown(enums::value_of::<Small>(name)));
        value_of("TWO")
            + &value_of("two")
            + &call(|| shown(enums::value_of::<Small>(None::<JString>)))
            + &call(|| shown(EnumSet::range(two, one)))
            + &call(|| shown(EnumSet::copy_of(&ArrayList::new::<Small>())))
            + &call(|| shown(EnumMap::from(&HashMap::new::<Small, i32>())))
            + &two.compare_to(&Small::FIVE).unwrap().to_string()
            + &two.equals(&Small::TWO).to_string()
            + &call(|| Ok(TreeMap::<Option<Small>, i32>::new().put(None, 1)))
            + &EnumSet::range(two, Small::FOUR).or_throw().shown()
    });
    c.report();
}

#[derive(Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
enum Small {
    ONE,
    TWO,
    THREE,
    FOUR,
    FIVE,
    SIX,
}

impl Enum for Small {
    const CLASS: &'static str = "JvmMaps$Small";

    fn values() -> Vec<Small> {
        use Small::*;
        vec![ONE, TWO, THREE, FOUR, FIVE, SIX]
    }

    fn ordinal(&self) -> i32 {
        *self as i32
    }

    fn name(&self) -> &'static str {
        ["ONE", "TWO", "THREE", "FOUR", "FIVE", "SIX"][*self as usize]
    }
}

// ----------------------------------------------------- orders and Object

/// A class of the program without an order, and one with an order.
macro_rules! class {
    ($name:ident, $class:literal, $order:expr) => {
        #[derive(Clone)]
        struct $name;

        impl Object for $name {
            fn class_name(&self) -> &str {
                $class
            }

            fn equals(&self, _other: &$name) -> bool {
                true
            }

            fn hash_code(&self) -> i32 {
                0
            }

            fn to_jstring(&self) -> JString {
                $class.into()
            }

            fn compare_to(&self, _other: &$name) -> Option<i32> {
                $order
            }
        }
    };
}

class!(Row, "shop.Main$Row", None);
class!(Name, "shop.Main$Name", Some(0));

#[derive(Clone)]
struct Size;

impl Enum for Size {
    const CLASS: &'static str = "shop.Main$Size";

    fn values() -> Vec<Size> {
        vec![Size]
    }

    fn ordinal(&self) -> i32 {
        0
    }

    fn name(&self) -> &'static str {
        "BIG"
    }
}

/// The text of a `ClassCastException` names the loader of each class, which
/// is another one for a program run from its source file (as the tables
/// are): these come from class files, run by JDK 25.
#[test]
fn values_without_a_common_order_throw_as_in_the_jdk() {
    const BOOT: &str = "module java.base of loader 'bootstrap'";
    const APP: &str = "unnamed module of loader 'app'";
    let (row, name, one) = (jvm::v(&Row), jvm::v(&Name), jvm::v(&1));
    let (a, list) = (jvm::v("a"), jvm::v(&ArrayList::new::<i32>()));
    let both = |a: &str, b: &str| format!("{a} and {b} are in {BOOT}");
    let each = |a: &str, x: &str, b: &str, y: &str| format!("{a} is in {x}; {b} is in {y}");
    let (row_class, name_class) = ("shop.Main$Row", "shop.Main$Name");
    let (int, order) = ("java.lang.Integer", "java.lang.Comparable");
    let (string, array_list) = ("java.lang.String", "java.util.ArrayList");
    let no_order = each(row_class, APP, order, BOOT);
    let mut fails = super::super::Fails::default();
    for (x, y, from, to, places) in [
        (&row, &row, row_class, order, no_order.clone()),
        (&name, &row, row_class, order, no_order),
        (&one, &a, int, string, both(int, string)),
        (&a, &one, string, int, both(string, int)),
        (
            &name,
            &one,
            name_class,
            int,
            each(name_class, APP, int, BOOT),
        ),
        (
            &one,
            &name,
            int,
            name_class,
            each(int, BOOT, name_class, APP),
        ),
        (&list, &list, array_list, order, both(array_list, order)),
    ] {
        let text = format!("class {from} cannot be cast to class {to} ({places})");
        let want = format!("!java.lang.ClassCastException: {text}");
        let list = ArrayList::from(&List::of([x.clone(), y.clone()]));
        let got = call(|| quiet(|| list.sort_natural()));
        fails.check(("sort", x, y), &got, &want);
        let got = call(|| Ok(TreeSet::from(&list).size()));
        fails.check(("tree", x, y), &got, &want);
        let queue = PriorityQueue::new();
        let got = call(|| Ok(list.into_iter().any(|x| !queue.add(x))));
        fails.check(("queue", x, y), &got, &want);
    }
    // One element is compared by a tree, and not by a sort.
    let list = ArrayList::from(&List::of([row]));
    assert_eq!(call(|| quiet(|| list.sort_natural())), "=");
    assert!(call(|| Ok(TreeSet::from(&list).size())).starts_with("!java.lang.ClassCast"));
    // Two enums have no text.
    let list = ArrayList::from(&List::of([jvm::v(&Small::ONE), jvm::v(&Size)]));
    let got = call(|| quiet(|| list.sort_natural()));
    fails.check("enums", &got, "!java.lang.ClassCastException");
    fails.report();
}

#[derive(Clone)]
struct Person {
    name: JString,
    age: i32,
    id: i64,
    score: f64,
}

/// Nothing here asks for the methods of a `Person`.
impl Object for Person {
    fn class_name(&self) -> &str {
        "JvmCases$Person"
    }

    fn equals(&self, _other: &Person) -> bool {
        unreachable!()
    }

    fn hash_code(&self) -> i32 {
        unreachable!()
    }

    fn to_jstring(&self) -> JString {
        unreachable!()
    }
}

#[test]
fn comparators_order_as_in_the_jdk() {
    let mut c = Cases::of(ORDER_CASES);
    c.case("java.util.Comparator", || {
        let person = |name: &str, age, id, score| Person {
            name: name.into(),
            age,
            id,
            score,
        };
        let all = ArrayList::from(&List::of([
            person("Kim", 30, 5, 1.5),
            person("Lee", 25, 9, f64::NAN),
            person("kim", 30, 2, -0.0),
            person("Choi", 25, 7, 0.0),
            person("Lee", 40, 1, 0.0),
        ]));
        let name = |p: Person| Ok(p.name);
        let age = || Comparator::comparing_int(|p: Person| Ok(p.age));
        let id = |p: Person| Ok(p.id);
        let score = |p: Person| Ok(p.score);
        let ignore_case =
            Comparator::new(|a: JString, b: JString| Ok(a.compare_to_ignore_case(&b)));
        let mut text = String::new();
        for by in [
            Comparator::comparing(name),
            Comparator::comparing_with(name, &Comparator::reverse_order()),
            Comparator::comparing_with(name, &ignore_case).then_comparing_int(|p| Ok(p.age)),
            age().then_comparing_long(id),
            Comparator::comparing_long(id).reversed(),
            Comparator::comparing_double(score).then_comparing_key(name),
            age().then_comparing_key_with(name, &Comparator::reverse_order()),
            age().reversed().then_comparing_double(score),
            age().then_comparing(&Comparator::comparing(id)),
        ] {
            let sorted = ArrayList::from(&all);
            sorted.sort(&by);
            for p in &sorted {
                text += &p.id.to_string();
            }
            text += &format!(" {} ", by.compare(&all.at(0), &all.at(2)));
        }
        text
    });
    c.case("the orders of Map.Entry", || {
        let m = Map::of([(JString::from("b"), 2), ("a".into(), 3), ("c".into(), 1)]);
        let all = ArrayList::from(&TreeMap::from(&m).entry_set());
        let mut text = String::new();
        for by in [
            Entry::comparing_by_value(),
            Entry::comparing_by_key(),
            Entry::comparing_by_value_with(&Comparator::reverse_order()),
            Entry::comparing_by_key_with(&Comparator::reverse_order()),
            Entry::comparing_by_value()
                .reversed()
                .then_comparing(&Entry::comparing_by_key()),
        ] {
            all.sort(&by);
            text += &all.shown();
        }
        text
    });
    c.case("an order that shows in nothing", || {
        let s = Set::of([3, 1, 2]);
        let by_enum = HashMap::from(&Map::of([(Small::TWO, 2), (Small::ONE, 1)]));
        let sorted = TreeMap::from(&by_enum);
        let a = ArrayList::from(&List::of([1, 2, 3, 4]));
        let c = HashSet::from(&by_enum.key_set());
        let (d, two) = (HashSet::from(&c), Map::entry(Small::TWO, 2));
        HashSet::from(&s).shown()
            + &TreeSet::from(&s).shown()
            + &s.equals(&HashSet::from(&s)).to_string()
            + &s.hash_code().to_string()
            + &collections::max(&s).or_throw().to_string()
            + &collections::min(&s).or_throw().to_string()
            + &collections::frequency(&s, &1).to_string()
            + &collections::disjoint(&s, &a).to_string()
            + &a.contains_all(&s).to_string()
            + &a.remove_all(&s).to_string()
            + &a.shown()
            + &by_enum.equals(&sorted).to_string()
            + &Map::equals(&sorted, &by_enum).to_string()
            + &sorted.shown()
            + &EnumMap::from(&by_enum).or_throw().shown()
            + &by_enum.contains_value(&2).to_string()
            + &by_enum.get(&Small::ONE).shown()
            + &TreeSet::from(&by_enum.key_set()).shown()
            + &Map::copy_of(&by_enum).size().to_string()
            + &by_enum.values().contains(&2).to_string()
            + &by_enum.values().contains(&3).to_string()
            + &by_enum.entry_set().contains(&two).to_string()
            + &c.contains_all(&d).to_string()
            + &c.equals(&d).to_string()
            + &c.equals(&by_enum.key_set()).to_string()
            + &Set::copy_of(&c).equals(&d).to_string()
            + &c.add_all(&List::of([Small::SIX, Small::FIVE])).to_string()
            + &c.remove_all(&d).to_string()
            + &TreeSet::from(&c).shown()
            + &d.retain_all(&Set::of([Small::ONE, Small::SIX])).to_string()
            + &d.shown()
            + &c.remove_all(&List::of([Small::FIVE, Small::ONE]))
                .to_string()
            + &c.shown()
            + &EnumSet::copy_of(&by_enum.key_set()).or_throw().shown()
            + &collections::max(&by_enum.values()).or_throw().shown()
            + &by_enum.key_set().remove(&Small::ONE).to_string()
            + &by_enum.shown()
            + &collections::disjoint(&c, &d).to_string()
    });
    c.report();
}

#[test]
fn values_of_type_object_act_as_in_the_jdk() {
    let mut c = Cases::of(OBJECT_CASES);
    c.case("java.lang.Object", || {
        let (a, one) = (JString::from("a"), List::of([1]));
        let all = ArrayList::from(&arrays::as_list(&Array::of([
            jvm::v(&1),
            jvm::v(&1_i64),
            jvm::v(&1.0),
            jvm::v(&1_f32),
            jvm::v(&u16::from(b'a')),
            jvm::v(&a),
            jvm::v(&true),
            V::Null,
            jvm::v(&one),
            jvm::v(&1),
            jvm::v(&1_i8),
            jvm::v(&1_i16),
        ])));
        let mut text = all.shown();
        for x in [jvm::v(&1_i64), jvm::v(&a), V::Null, jvm::v(&List::of([1]))] {
            text += &all.index_of(&x).to_string();
        }
        text += &all.contains(&jvm::v(&2)).to_string();
        text += &all.hash_code().to_string();
        for o in &all {
            let class = o.class_name();
            text += match class.rsplit('.').next() {
                _ if o.is_null() => "null",
                _ if class.starts_with("java.util") => "list",
                name => name.unwrap(),
            };
            text += &o.downcast::<i32>().is_some().to_string();
            text += &o.downcast::<JString>().is_some().to_string();
        }
        let m: Map<V, V> = HashMap::new();
        for o in &all {
            m.put(o, jvm::v(&m.size()));
        }
        text += &m.shown();
        text += &m.get(&jvm::v(&a)).shown();
        text += &m.get(&jvm::v(&1)).shown();
        let mixed = arrays::as_list(&Array::of([jvm::v(&1), jvm::v("1")]));
        let ints = arrays::as_list(&Array::of([jvm::v(&1), jvm::v(&1)]));
        text + &mixed.equals(&ints).to_string()
    });
    c.case("copies of a handle", || {
        let a = StringBuilder::from_text("a");
        let b = a.clone();
        b.append("b");
        let r = Random::new(42);
        let s = r.clone();
        let x = Array::of([1, 2]);
        let (y, z) = (x.clone(), x.clone_array());
        y.put(0, 5);
        let all = ArrayList::from(&List::of([x.clone(), z.clone()]));
        all.at(0).put(1, 6);
        let names = [(1, JString::from("a")), (2, "b".into()), (3, "c".into())];
        let t = TreeMap::from(&Map::of(names));
        let (head, tail) = (t.head_map(&2), t.tail_map(&2));
        let part = t.sub_map(&1, &3).or_throw();
        tail.put(4, "d".into());
        a.shown()
            + &a.equals(&b).to_string()
            + &a.equals(&StringBuilder::from_text("ab")).to_string()
            + &format!(
                "{}{}{}",
                r.next_int(),
                s.next_int(),
                r.next_int_below(100).or_throw()
            )
            + &arrays::to_string(&x).to_string()
            + &arrays::to_string(&z).to_string()
            + &x.same(&y).to_string()
            + &x.equals(&z).to_string()
            + &arrays::equals(&x, &z).to_string()
            + &all.index_of(&y).to_string()
            + &all.contains(&Array::of([5, 6])).to_string()
            + &head.shown()
            + &tail.shown()
            + &part.shown()
            + &t.shown()
            + &TreeSet::from(&t.key_set()).tail_set(&3).shown()
    });
    c.case("arrays of three dimensions", || {
        let a = Array::<i32>::new_3d(2, 3, 1).or_throw();
        a.at(1).at(2).put(0, 5);
        let names = || Array::of([Array::of([Some(JString::from("a")), None]), Array::of([])]);
        let b = names();
        arrays::deep_to_string(&a).to_string()
            + &arrays::deep_to_string(&b).to_string()
            + &a.length().to_string()
            + &a.at(1).length().to_string()
            + &call(|| Ok(Array::<i32>::new_3d(1, 2, -3)?.length()))
            + &arrays::deep_equals(&a, &a.clone_array()).to_string()
            + &arrays::deep_equals(&b, &names()).to_string()
    });
    c.report();
}

/// A class whose objects are what they are, not what they hold.
#[derive(Clone)]
struct Circle(Rc<Cell<i32>>);

impl Object for Circle {
    fn class_name(&self) -> &str {
        "shop.Main$Circle"
    }

    fn equals(&self, other: &Circle) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn hash_code(&self) -> i32 {
        jvm::hash::identity(&self.0)
    }

    fn to_jstring(&self) -> JString {
        format!("circle {}", self.0.get()).into()
    }
}

/// A closed interface as a converted program has it.
#[derive(Clone)]
enum Shape {
    Circle(Circle),
    Named(Name),
}

impl Object for Shape {
    fn class_name(&self) -> &str {
        match self {
            Shape::Circle(c) => c.class_name(),
            Shape::Named(n) => n.class_name(),
        }
    }

    fn equals(&self, other: &Shape) -> bool {
        self.to_v().equals(&other.to_v())
    }

    fn hash_code(&self) -> i32 {
        self.to_v().hash_code()
    }

    fn to_jstring(&self) -> JString {
        self.to_v().to_jstring()
    }

    fn to_v(&self) -> V {
        match self {
            Shape::Circle(c) => c.to_v(),
            Shape::Named(n) => n.to_v(),
        }
    }
}

#[test]
fn an_interface_as_an_object_is_the_object_inside() {
    let circle = Circle(Rc::new(Cell::new(1)));
    let (shape, named) = (Shape::Circle(circle.clone()), Shape::Named(Name));
    let v = jvm::v(&shape);
    assert!(v.downcast::<Circle>().unwrap().equals(&circle));
    assert!(v.downcast::<Name>().is_none() && v.downcast::<Shape>().is_none());
    assert!(v.equals(&jvm::v(&circle)) && v.same(&jvm::v(&circle)));
    assert_eq!(v.hash_code(), jvm::v(&circle).hash_code());
    assert!(!v.equals(&jvm::v(&Circle(Rc::new(Cell::new(1))))));
    // Two kinds of the interface are never equal, two of one kind may be.
    assert!(!shape.equals(&named) && named.equals(&Shape::Named(Name)));
    // As an element: found by the object, not by what is around it.
    let all: List<Shape> = ArrayList::from(&List::of([named, shape.clone()]));
    circle.0.set(2);
    assert_eq!(all.shown(), "[shop.Main$Name, circle 2]");
    assert_eq!(all.index_of(&shape), 1);
    let objects: Set<V> = HashSet::new();
    assert!(objects.add(v) && !objects.add(jvm::v(&circle)));
    // Its hash code changes from run to run: one element has no order.
    assert_eq!(objects.shown(), "[circle 2]");
    objects.add(jvm::v(&1));
    let stop = stopped(|| _ = objects.shown());
    assert!(stop.starts_with("the order of this HashMap or HashSet"));
    // A function is equal to itself alone.
    let f: jvm::Func1<i32, i32> = Rc::new(|x| Ok(x + 1));
    let g: jvm::Func1<i32, i32> = Rc::new(|x| Ok(x + 1));
    assert!(f.equals(&f.clone()) && !f.equals(&g));
    let both = List::of([f, g]);
    assert_eq!(both.at(1)(4).unwrap(), 5);
}

// ------------------------------------------------- the ends of a program

/// What the runtime does not know, as a panic.
fn stopped(body: impl FnOnce()) -> String {
    let stop = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)).unwrap_err();
    stop.downcast_ref::<String>().unwrap().clone()
}

#[test]
fn a_try_catches_exceptions_and_no_stop() {
    let a = ArrayList::from(&List::of([3, 1, 2]));
    // The exception of a comparator has no `Result`; the other one has.
    let thrown = jvm::attempt(|| {
        a.sort(&failing(2));
        Ok(0)
    });
    assert_eq!(res(thrown), "!java.lang.IllegalStateException: compare 2 1");
    let given = jvm::attempt(|| a.get(7));
    let message = "!java.lang.IndexOutOfBoundsException: Index 7 out of bounds for length 3";
    assert_eq!(res(given), message);
    // The one inside takes the exception, the one outside sees none.
    let throws = || -> Result<i32, Throwable> { jvm::throw(illegal_state("x")) };
    let inside = jvm::attempt(|| Ok(jvm::attempt(throws))).unwrap();
    assert_eq!(res(inside), "!java.lang.IllegalStateException: x");
    // A callback that ends with `?` gives the exception to its caller.
    let nested = jvm::attempt(|| a.remove_if(|x| Ok(a.get(x)? == 2)));
    assert_eq!(res(nested), message.replace('7', "3"));
    // Nothing is still borrowed: the same list takes every kind of call.
    a.add(0);
    a.sort_natural();
    assert_eq!(a.shown(), "[0, 1, 2, 3]");

    let m: Map<Small, i32> = HashMap::from(&Map::of([(Small::ONE, 1), (Small::TWO, 2)]));
    let stop = stopped(|| _ = jvm::attempt(|| Ok(m.shown())));
    let order = "the order of this HashMap or HashSet, which changes from run to run,";
    assert_eq!(stop, format!("{order} is outside rustport's JVM runtime"));
    // The map is whole after it as well.
    m.remove(&Small::ONE);
    assert_eq!(m.shown(), "{TWO=2}");
    // A panic of the program itself is no exception either.
    let own = stopped(|| _ = jvm::attempt(|| -> Result<(), Throwable> { panic!("{}", 1) }));
    assert_eq!(own, "1");
}

/// `run_main` ends the process, so the test runs itself again for each end
/// and looks at what the second process wrote (JDK 25 without the lines of
/// the stack).
#[test]
fn run_main_ends_the_program_as_java_does() {
    let variable = "RUSTPORT_TEST_JVM_END";
    if let Some(end) = std::env::var_os(variable) {
        jvm::run_main(|| {
            jvm::system::out_println("before");
            match end.to_str().unwrap() {
                "thrown" => {
                    HashMap::new().put(key(1, 1), 1);
                }
                "result" => {
                    ArrayList::new::<i32>().get(3)?;
                }
                "stop" => {
                    let both = [(Small::ONE, 1), (Small::TWO, 2)];
                    jvm::system::out_println(&HashMap::from(&Map::of(both)));
                }
                _ => jvm::system::out_println("after"),
            }
            Ok(())
        });
        return;
    }
    let main = "Exception in thread \"main\" ";
    let index = "java.lang.IndexOutOfBoundsException: Index 3 out of bounds for length 0";
    for (end, status, out, err) in [
        ("fine", 0, "before\nafter\n", String::new()),
        (
            "thrown",
            1,
            "before\n",
            format!("{main}java.lang.IllegalStateException: hashCode\n"),
        ),
        ("result", 1, "before\n", format!("{main}{index}\n")),
        (
            "stop",
            101,
            "before\n",
            "is outside rustport's JVM runtime\n".into(),
        ),
    ] {
        let run = crate::exec::run(&crate::exec::Spec {
            argv: vec![
                std::env::current_exe().unwrap().into(),
                "--exact".into(),
                "--nocapture".into(),
                std::thread::current().name().unwrap().into(),
            ],
            cwd: std::env::temp_dir(),
            env: crate::exec::Env::Clean(vec![(variable.into(), end.into())]),
            stdin: crate::exec::Stdin::Null,
            timeout: std::time::Duration::from_secs(60),
            output_cap: 64 * 1024,
            limits: None,
            confine: None,
        })
        .unwrap();
        let (got_out, got_err) = (
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr),
        );
        assert_eq!(run.status.code(), Some(status), "{end}: {got_err}");
        // The test harness writes around it.
        assert!(got_out.contains(out), "{end}: {got_out}");
        assert_eq!(got_out.contains("after"), end == "fine", "{end}: {got_out}");
        match end {
            "stop" => assert!(got_err.contains(&err), "{end}: {got_err}"),
            _ => assert_eq!(got_err, err, "{end}"),
        }
    }
}
