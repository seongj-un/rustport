//! The maps and sets of the JVM runtime against JDK 25: the programs of
//! `JvmMaps.java`, step by step.

use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::rc::Rc;

use super::*;
use jvm::{
    Entry, Enum, EnumMap, EnumSet, HashMap, HashSet, LinkedHashMap, LinkedHashSet, Map, Set,
    SimpleEntry, TreeMap, TreeSet,
};

/// Any map, by its own handle. The last is one of
/// `Collections.unmodifiableSortedMap`, which is no `NavigableMap`.
#[derive(Clone)]
enum M {
    Map(Map<E, E>),
    Tree(TreeMap<E, E>),
    Sorted(TreeMap<E, E>),
}

impl M {
    fn all(&self) -> Map<E, E> {
        match self {
            M::Map(m) => m.clone(),
            M::Tree(m) | M::Sorted(m) => m.clone().into(),
        }
    }
}

/// What the keys of a run are multiplied with: with 16 they share the bins
/// of a small table.
type Scale = i32;

fn some_key(r: &mut Rng, scale: Scale) -> E {
    some(r).map(|i| i * scale)
}

fn some_entries(r: &mut Rng, scale: Scale, most: u64) -> Map<E, E> {
    let m = LinkedHashMap::new();
    for _ in 0..r.below(most + 1) {
        let key = some_key(r, scale);
        m.put(key, some(r));
    }
    m
}

fn is_heads(r: &mut Rng) -> bool {
    r.below(2) == 0
}

fn empty_tree<V: Object>(by: Option<Comparator<E>>) -> TreeMap<E, V> {
    by.map_or_else(TreeMap::new, |by| TreeMap::with_comparator(&by))
}

fn new_map(r: &mut Rng, scale: Scale, vars: &[M]) -> Result<M, Throwable> {
    let v = pick(r, vars);
    let s = some_entries(r, scale, 9);
    let (a, b) = (some_key(r, scale), some_key(r, scale));
    let x = some(r);
    let (i, j) = (is_heads(r), is_heads(r));
    let by = order(r);
    let op = r.below(22);
    let n = r.below(20) as i32 - 1;
    if op < 6 || op > 9 && r.below(3) > 0 {
        s.remove(&None);
    }
    let all = v.all();
    Ok(M::Map(match op {
        0 => return Ok(M::Tree(TreeMap::from(&s))),
        1 | 2 => {
            let m = empty_tree(by);
            m.put_all(&s);
            return Ok(M::Tree(m));
        }
        3 => return Ok(M::Tree(TreeMap::from(&all))),
        4 => {
            return Ok(M::Tree(match &v {
                M::Map(_) => TreeMap::new(),
                M::Tree(t) | M::Sorted(t) => TreeMap::from(t),
            }));
        }
        5 => {
            let m = TreeMap::new();
            m.put_all(&all);
            return Ok(M::Tree(m));
        }
        6 => HashMap::from(&s),
        7 => HashMap::from(&all),
        8 => {
            let m = HashMap::with_capacity(n)?;
            m.put_all(&s);
            m
        }
        9 => LinkedHashMap::from(&all),
        10 => {
            let m = LinkedHashMap::with_access_order(n, 0.75, true)?;
            m.put_all(&s);
            m
        }
        11 => collections::unmodifiable_map(&all),
        12 if n % 2 == 0 => collections::empty_map(),
        12 => collections::singleton_map(a, x),
        13 if n % 2 == 0 => Map::of([]),
        13 => Map::of([(a, x)]),
        14 if size_of(&all.key_set()) > 1 => s,
        14 => Map::copy_of(&all),
        _ => {
            let t = match v {
                M::Map(_) => return Ok(M::Tree(TreeMap::from(&s))),
                M::Sorted(t) => return Ok(M::Sorted(t.head_map(&a))),
                M::Tree(t) => t,
            };
            return Ok(M::Tree(match op {
                15 => t.descending_map(),
                16 => t.head_map_to(&a, i),
                17 => t.tail_map_from(&a, i),
                18 | 19 => t.sub_map_between(&a, i, &b, j)?,
                20 => t.sub_map(&a, &b)?,
                _ => return Ok(M::Sorted(collections::unmodifiable_sorted_map(&t))),
            }));
        }
    }))
}

/// A change of any map for a callback.
fn map_change(r: &mut Rng, scale: Scale, vars: &[M]) -> Side {
    let m = pick(r, vars).all();
    let many = some_entries(r, scale, 20);
    let k = some_key(r, scale);
    let x = some(r);
    let op = r.below(8);
    let left = match r.below(3) {
        0 => r.below(5) as i32,
        _ => -1,
    };
    Side::new(left, move || {
        match op {
            0 | 1 => {
                m.put(k, x);
            }
            2 => m.put_all(&many),
            3 | 4 => {
                m.remove(&k);
            }
            5 => m.clear(),
            6 => {
                m.get(&k);
            }
            _ => return Err(illegal_state("callback")),
        }
        Ok(())
    })
}

#[test]
fn maps_match_the_jdk() {
    sweep(MAP_SWEEP, |r, d| {
        let scale = pick(r, &[1, 1, 16, 7]);
        let mut vars = [
            M::Map(HashMap::from(&some_entries(r, scale, 9))),
            M::Map(LinkedHashMap::from(&some_entries(r, scale, 9))),
            M::Tree(TreeMap::new()),
        ];
        let iterator = |v: &M| v.all().entry_set().iterator();
        let mut its = [iterator(&vars[0]), iterator(&vars[1])];
        let mut kept: [Entry<E, E>; 2] =
            [Map::entry(Some(1), Some(2)), Map::entry(Some(3), Some(4))];
        for _ in 0..50 {
            let at = r.below(3) as usize;
            let which = r.below(2) as usize;
            let m = vars[at].clone();
            let mut line = match r.below(5) {
                0 => view_step(r, scale, &m.all(), &vars),
                1 => entry_step(r, scale, &m.all(), &vars),
                2 => match &m {
                    M::Tree(m) => sorted_step(r, scale, m),
                    _ => String::new(),
                },
                _ => map_step(r, scale, &m.all(), &vars),
            };
            if r.below(3) == 0 {
                line += " new";
                line += &call(|| {
                    vars[at] = new_map(r, scale, &vars)?;
                    Ok(vars[at].all().class_name().to_string())
                });
            }
            if r.below(3) == 0 {
                line += " it";
                line += &call(|| {
                    its[which] = iterator(&vars[at]);
                    Ok("")
                });
            }
            for _ in 0..r.below(4) {
                let what = r.below(7);
                let x = some(r);
                let got = call(|| {
                    Ok(match what {
                        0 => its[which].has_next().show(),
                        1 => {
                            its[which].remove()?;
                            String::new()
                        }
                        2 => kept[which].set_value(x).show(),
                        3 => {
                            let is_equal = kept[which].equals(&kept[1 - which]);
                            format!("{is_equal} {}", kept[which].hash_code())
                        }
                        _ => {
                            kept[which] = its[which].next()?;
                            format!("{:?}", kept[which])
                        }
                    })
                });
                line += &format!(" it{what}{got}");
            }
            for v in &vars {
                line += " ";
                line += &text(&v.all());
            }
            line += &text(&kept[0]);
            line += &text(&kept[1]);
            d.add(&line);
        }
    });
}

fn map_step(r: &mut Rng, scale: Scale, m: &Map<E, E>, vars: &[M]) -> String {
    let other = pick(r, vars).all();
    let op = match size_of(&m.key_set()) {
        31.. => 0,
        _ => r.below(27),
    };
    let rest = r.below(5) as i32;
    let k = some_key(r, scale);
    let x = some(r);
    let side = map_change(r, scale, vars);
    let seen = RefCell::new(String::new());
    let see = |text: String| {
        *seen.borrow_mut() += &text;
        side.tick()
    };
    let both = |a: E, b: E| see(format!("{}={},", a.show(), b.show()));
    let got = call(|| match op {
        0 => quiet(|| m.clear()),
        1..=3 => maybe(m.put(k, x)),
        4 => maybe(m.get(&k)),
        5 => maybe(m.remove(&k)),
        6 => maybe(m.put_if_absent(k, x)),
        7 => maybe(m.replace(k, x)),
        8 => Ok(m.get_or_default(&k, Some(99)).show()),
        9 => Ok(m.contains_key(&k).show()),
        10 => Ok(m.contains_value(&x).show()),
        11 => quiet(|| m.put_all(&other)),
        12 => Ok(format!("{} {}", m.equals(&other), m.hash_code())),
        13 | 14 => maybe(m.merge(k, x, |a, b| {
            see(a.show() + &b.show())?;
            let sum = a.zip(b).map(|(a, b)| a * 2 + b);
            Ok((rest != 0).then_some(sum))
        })?),
        15 | 16 => maybe(m.compute(k, |a, b| {
            let b = b.flatten();
            see(a.show() + &b.show())?;
            Ok((rest != 0).then_some(Some(b.unwrap_or(0) + 1)))
        })?),
        17 => maybe(m.compute_if_present(k, |a, b| {
            see(a.show() + &b.show())?;
            Ok((rest != 0).then_some(b.map(|b| b + 1)))
        })?),
        18 | 19 => maybe(m.compute_if_absent_or_null(k, |a| {
            see(a.show())?;
            Ok((rest != 0).then_some(Some(rest)))
        })?),
        20 | 21 => m.for_each(both).map(|()| String::new()),
        22 => {
            m.replace_all(|a, b| {
                both(a, b)?;
                Ok(match b {
                    Some(b) if b % 5 == rest => None,
                    Some(b) => Some(b % 12 + 1),
                    None => Some(1),
                })
            })?;
            Ok(String::new())
        }
        23 => {
            for e in m.entry_set() {
                *seen.borrow_mut() += &format!("{e:?},");
                if rest == 1 {
                    e.set_value(x);
                }
                side.tick()?;
            }
            Ok(String::new())
        }
        24 => {
            for a in m.key_set() {
                both(a, m.get(&a).flatten())?;
            }
            Ok(String::new())
        }
        25 => Ok(format!("{} {}", m.size(), m.is_empty())),
        _ => {
            for b in m.values() {
                see(b.show() + ",")?;
            }
            Ok(String::new())
        }
    });
    format!("m{op}{got} {}", seen.borrow())
}

/// The keys and values as collections, among those of other maps.
fn view_step(r: &mut Rng, scale: Scale, m: &Map<E, E>, vars: &[M]) -> String {
    let keys = pick(r, vars).all().key_set();
    let values = pick(r, vars).all().values();
    let list = ArrayList::new();
    for _ in 0..r.below(9) {
        list.add(some_key(r, scale));
    }
    let others = [C::Set(keys), C::Other(values), C::List(list)];
    let view = match r.below(2) {
        0 => m.key_set().to_collection(),
        _ => m.values(),
    };
    format!("v{}", collection_step(r, &view, &others))
}

fn entry_step(r: &mut Rng, scale: Scale, m: &Map<E, E>, vars: &[M]) -> String {
    let s = m.entry_set();
    let other = pick(r, vars).all().entry_set();
    let op = r.below(12);
    let rest = r.below(3) as i32;
    let key = some_key(r, scale);
    let e = SimpleEntry::new(key, some(r));
    let side = map_change(r, scale, vars);
    let seen = RefCell::new(String::new());
    let see = |x: &Entry<E, E>| {
        write!(seen.borrow_mut(), "{x:?},").unwrap();
    };
    let got = call(|| {
        Ok(match op {
            0 => s.contains(&e).show(),
            1 => s.remove(&e).show(),
            2 => s.remove_all(&other).show(),
            3 => s.retain_all(&other).show(),
            4 | 5 => {
                let removed = s.remove_if(|x| {
                    see(&x);
                    side.tick()?;
                    Ok(x.hash_code() % 3 == rest)
                });
                removed?.show()
            }
            6 => {
                s.for_each(|x| {
                    see(&x);
                    if rest == 1 {
                        x.set_value(e.get_value());
                    }
                    side.tick()
                })?;
                String::new()
            }
            7 => format!("{} {}{s:?}", s.equals(&other), s.hash_code()),
            8 => quiet(|| s.clear())?,
            9 => format!("{:?}", ArrayList::from(&s)),
            10 => s.contains_all(&other).show(),
            _ => s.add(e.clone()).show(),
        })
    });
    format!("e{op}{got} {}", seen.borrow())
}

fn entry_text(e: Option<Entry<E, E>>) -> Result<String, Throwable> {
    Ok(e.map_or("null".into(), |e| format!("{e:?}")))
}

fn sorted_step(r: &mut Rng, scale: Scale, m: &TreeMap<E, E>) -> String {
    let op = r.below(26);
    let (a, b) = (some_key(r, scale), some_key(r, scale));
    let (i, j) = (is_heads(r), is_heads(r));
    let got = call(|| match op {
        0 => taken(m.first_key()),
        1 => taken(m.last_key()),
        2 => entry_text(m.first_entry()),
        3 => entry_text(m.last_entry()),
        4 | 5 => entry_text(m.poll_first_entry()),
        6 | 7 => entry_text(m.poll_last_entry()),
        8 => maybe(m.floor_key(&a)),
        9 => maybe(m.ceiling_key(&a)),
        10 => maybe(m.higher_key(&a)),
        11 => maybe(m.lower_key(&a)),
        12 => entry_text(m.floor_entry(&a)),
        13 => entry_text(m.ceiling_entry(&a)),
        14 => entry_text(m.higher_entry(&a)),
        15 => entry_text(m.lower_entry(&a)),
        16 => Ok(format!("{:?}", m.descending_map())),
        17 => Ok(format!("{:?}", m.navigable_key_set())),
        18 => Ok(format!("{:?}", m.descending_key_set())),
        19 => Ok(format!("{:?}", m.head_map_to(&a, i))),
        20 => Ok(m.tail_map_from(&a, i).size().show()),
        21 => {
            let part = || m.sub_map_between(&a, i, &b, j);
            Ok(format!("{:?} {}", part()?, part()?.size()))
        }
        22 => {
            let part = m.descending_map().sub_map_between(&a, i, &b, j)?;
            entry_text(part.first_entry())
        }
        23 => {
            let part = m.navigable_key_set().sub_set_between(&a, i, &b, j)?;
            Ok(format!("{part:?}"))
        }
        24 => maybe(m.first_entry().map(|e| e.set_value(Some(1)))),
        _ => {
            let is_equal = TreeMap::from(m).equals(m);
            let keys = TreeSet::from(&m.navigable_key_set());
            Ok(format!("{is_equal} {:?}", keys.descending_set()))
        }
    });
    format!("n{op}{got}")
}

// ---------------------------------------------------------------- sets

fn new_set(r: &mut Rng, vars: &[C]) -> Result<C, Throwable> {
    let v = pick(r, vars);
    let s = ArrayList::from(&arrays::as_list(&somes(r, 16).into()));
    let (a, b) = (some(r), some(r));
    let (i, j) = (is_heads(r), is_heads(r));
    let by = order(r);
    let op = r.below(24);
    let n = r.below(20) as i32 - 1;
    if r.below(3) > 0 {
        s.remove_if(|y| Ok(y.is_none()))?;
    }
    let all = v.all();
    Ok(match op {
        0 => C::Set(HashSet::from(&s)),
        1 => C::Set(HashSet::from(&all)),
        2 => {
            let set = HashSet::with_capacity(n)?;
            set.add_all(&all);
            C::Set(set)
        }
        3 => C::Set(LinkedHashSet::from(&s)),
        4 => C::Set(LinkedHashSet::from(&all)),
        5 | 6 => {
            let set = by.map_or_else(TreeSet::new, |by| TreeSet::with_comparator(&by));
            set.add_all(&s);
            C::Tree(set)
        }
        7 => C::Tree(TreeSet::from(&s)),
        8 => C::Tree(TreeSet::from(&all)),
        9 => C::Tree(match &v {
            C::Tree(t) | C::Sorted(t) => TreeSet::from(t),
            _ => TreeSet::new(),
        }),
        10 if n % 2 == 0 => C::Set(collections::empty_set()),
        10 => C::Set(collections::singleton(a)),
        11 if n % 2 == 0 => C::Set(Set::of([])),
        11 => C::Set(Set::of([a])),
        12 if size_of(&all) > 1 => C::List(s),
        12 => C::Set(Set::copy_of(&all)),
        13 => C::Set(match &v {
            C::Set(set) => collections::unmodifiable_set(set),
            C::Tree(t) | C::Sorted(t) => collections::unmodifiable_set(&t.clone().into()),
            _ => HashSet::new(),
        }),
        14 => C::Other(collections::unmodifiable_collection(&all)),
        15 => C::Queue(PriorityQueue::from(&all)),
        16 => C::List(ArrayList::from(&all)),
        _ => {
            let t = match v {
                C::Tree(t) => t,
                C::Sorted(t) => return Ok(C::Sorted(t.tail_set(&a))),
                _ => return Ok(C::Tree(TreeSet::from(&s))),
            };
            C::Tree(match op {
                17 => t.descending_set(),
                18 => t.head_set_to(&a, i),
                19 => t.tail_set_from(&a, i),
                20 | 21 => t.sub_set_between(&a, i, &b, j)?,
                22 => t.sub_set(&a, &b)?,
                _ => return Ok(C::Sorted(collections::unmodifiable_sorted_set(&t))),
            })
        }
    })
}

#[test]
fn sets_match_the_jdk() {
    sweep(SET_SWEEP, |r, d| {
        let of = |numbers: Vec<E>| arrays::as_list(&numbers.into());
        let vars = vec![
            C::Set(HashSet::from(&of(somes(r, 12)))),
            C::Tree(TreeSet::new()),
            C::Set(LinkedHashSet::from(&of(somes(r, 12)))),
        ];
        run_collections(r, d, vars, new_set, |r, c| match c {
            C::Tree(s) => sorted_set_step(r, s),
            _ => String::new(),
        });
    });
}

fn sorted_set_step(r: &mut Rng, s: &TreeSet<E>) -> String {
    let op = r.below(16);
    let (a, b) = (some(r), some(r));
    let (i, j) = (is_heads(r), is_heads(r));
    let got = call(|| match op {
        0 => taken(s.first()),
        1 => taken(s.last()),
        2 => maybe(s.floor(&a)),
        3 => maybe(s.ceiling(&a)),
        4 => maybe(s.higher(&a)),
        5 => maybe(s.lower(&a)),
        6 => maybe(s.poll_first()),
        7 => maybe(s.poll_last()),
        8 => Ok(format!("{:?}", s.descending_set())),
        9 => {
            let back = ArrayList::new();
            let it = s.descending_iterator();
            while it.has_next() {
                back.add(it.next()?);
            }
            Ok(format!("{back:?}"))
        }
        10 => Ok(format!("{:?}", s.head_set(&a))),
        11 => Ok(format!("{:?}", s.tail_set(&a))),
        12 => Ok(format!("{:?}", s.sub_set(&a, &b)?)),
        13 => {
            let part = || s.sub_set_between(&a, i, &b, j);
            Ok(format!("{:?} {}", part()?, part()?.size()))
        }
        _ => Ok(s.add(a).show()),
    });
    format!("t{op}{got}")
}

// ----------------------------------- how a tree compares, and its shape

/// The keys record how they are compared, some by orders that break the
/// rules.
#[test]
fn trees_compare_as_those_of_the_jdk() {
    sweep(TREE_SWEEP, |r, d| {
        let kind = pick(r, &[0, 1, 2, 3, 4, 5]);
        let range = pick(r, &[20, 200, 3000]);
        let (calls, log) = (Rc::new(Cell::new(-1)), Rc::new(Cell::new(0)));
        let item = |r: &mut Rng| Item {
            n: r.below(range) as i32,
            kind,
            calls: calls.clone(),
            log: log.clone(),
        };
        let mut m: TreeMap<Item, i32> = match r.below(2) {
            0 => TreeMap::new(),
            _ => TreeMap::with_comparator(&Comparator::new(|x: Item, y: Item| x.compare(&y))),
        };
        for step in 0..60 {
            let op = r.below(14);
            let k = item(r);
            let n = r.below(12);
            let some: Vec<Item> = (0..n).map(|_| item(r)).collect();
            calls.set(match r.below(12) {
                0 => r.below(6) as i32,
                _ => -1,
            });
            let got = call(|| {
                Ok(match op {
                    0..=3 => {
                        for x in some {
                            m.put(x, step);
                        }
                        String::new()
                    }
                    4 | 5 => {
                        for x in some {
                            m.remove(&x);
                        }
                        String::new()
                    }
                    6 => m.get(&k).show(),
                    7 => text_or_null(m.floor_key(&k)),
                    8 => text_or_null(m.higher_entry(&k)),
                    9 => m.merge(k, 1, |a, b| Ok(a.wrapping_add(b)))?.show(),
                    10 => m.compute_if_absent(k, |_| Ok(step))?.show(),
                    11 => {
                        let new = m.compute(k, |_, old| Ok(old.is_none().then_some(step)));
                        new?.show()
                    }
                    12 => {
                        let mut at = 0;
                        m.key_set().remove_if(|_| {
                            at += 1;
                            Ok((at - 1) % 3 == 0)
                        })?;
                        String::new()
                    }
                    _ => text_or_null(m.poll_first_entry()),
                })
            });
            calls.set(-1);
            if r.below(12) == 0 {
                m = TreeMap::from(&m);
            }
            d.add(&format!("{op}{got} {:x} {m:?}", log.get()));
        }
    });
}

#[test]
fn parts_of_trees_compare_as_those_of_the_jdk() {
    sweep(PART_SWEEP, |r, d| {
        let kind = pick(r, &[0, 1, 2]);
        let range = pick(r, &[8, 20]);
        let (calls, log) = (Rc::new(Cell::new(-1)), Rc::new(Cell::new(0)));
        let item = |r: &mut Rng| Item {
            n: r.below(range) as i32,
            kind,
            calls: calls.clone(),
            log: log.clone(),
        };
        let m: TreeMap<Item, i32> = TreeMap::new();
        let mut part = m.clone();
        for step in 0..60 {
            let op = r.below(37);
            let (k, k2) = (item(r), item(r));
            let (i, j) = (is_heads(r), is_heads(r));
            calls.set(match r.below(12) {
                0 => r.below(6) as i32,
                _ => -1,
            });
            if step % 3 == 0 {
                call(|| Ok(m.put(k2.clone(), step)));
            }
            let p = part.clone();
            if r.below(5) == 0 {
                part = m.clone();
            }
            let got = call(|| part_step(op, step, &m, &p, &mut part, (k, i), (k2, j)));
            calls.set(-1);
            let logged = format!("{op}{got} {:x}", log.get());
            d.add(&format!("{logged} {}{m:?}", text(&p)));
        }
    });
}

/// One step on the part `p` of `m`. A step may make another part of it.
fn part_step(
    op: u64,
    step: i32,
    m: &TreeMap<Item, i32>,
    p: &TreeMap<Item, i32>,
    part: &mut TreeMap<Item, i32>,
    (k, i): (Item, bool),
    (k2, j): (Item, bool),
) -> Result<String, Throwable> {
    Ok(match op {
        0 => p.size().show(),
        1 => p.is_empty().show(),
        2 => p.get(&k).show(),
        3 => p.get_or_default(&k, 99).show(),
        4 => p.contains_key(&k).show(),
        5 => p.contains_value(&(step - 3)).show(),
        6 => p.put(k, step).show(),
        7 => p.put_if_absent(k, step).show(),
        8 => p.replace(k, step).show(),
        9 => p.remove(&k).show(),
        10 => p.merge(k, 1, |a, b| Ok(a.wrapping_add(b)))?.show(),
        11 => {
            let new = p.compute(k, |_, old| Ok(old.is_none().then_some(step)));
            new?.show()
        }
        12 => p.compute_if_absent(k, |_| Ok(step))?.show(),
        13 => {
            let new = p.compute_if_present(k, |_, old| Ok((old % 2 != 0).then_some(1)));
            new?.show()
        }
        14 => p.first_key()?.to_jstring().show(),
        15 => text_or_null(p.last_entry()),
        16 => text_or_null(p.floor_key(&k)),
        17 => text_or_null(p.ceiling_entry(&k)),
        18 => text_or_null(p.lower_entry(&k)),
        19 => text_or_null(p.higher_key(&k)),
        20 => text_or_null(p.poll_first_entry()),
        21 => text_or_null(p.poll_last_entry()),
        22..=25 => {
            *part = match op {
                22 => p.descending_map(),
                23 => p.head_map_to(&k, i),
                24 => p.tail_map_from(&k, i),
                _ => p.sub_map_between(&k, i, &k2, j)?,
            };
            String::new()
        }
        26 => p.key_set().remove(&k).show(),
        27 => {
            let entry = Map::entry(k, step - 2);
            let removed = p.entry_set().remove(&entry);
            format!("{removed} {}", p.entry_set().contains(&entry))
        }
        28 => {
            let keys = arrays::as_list(&vec![k, k2].into());
            let removed = p.key_set().remove_all(&keys);
            let first = p.navigable_key_set().poll_first();
            format!("{removed} {}", text_or_null(first))
        }
        29 => {
            let tail = m.tail_map_from(&k, true).key_set();
            p.key_set().retain_all(&tail).show()
        }
        30 => p.values().remove(&(step - 4)).show(),
        31 => format!("{} {}", p.equals(m), m.equals(p)),
        32 => {
            let head = p.navigable_key_set().head_set_to(&k, i);
            let head = format!("{head:?}");
            format!(
                "{head} {}",
                p.descending_key_set().first()?.to_jstring().show()
            )
        }
        33 => {
            if step % 4 == 0 {
                p.clear();
            }
            String::new()
        }
        34 => TreeMap::from(p).last_key()?.to_jstring().show(),
        35 => {
            p.replace_all(|_, old| Ok(old + 1))?;
            String::new()
        }
        _ => {
            let values = HashSet::from(&p.values());
            let keys = ArrayList::from(&p.key_set());
            format!("{} {keys:?}", values.size())
        }
    })
}

fn text_or_null(x: Option<impl Object>) -> String {
    x.map_or("null".into(), |x| x.to_jstring().show())
}

// --------------------------------------------------------------- enums

/// The enum `Small` has 6 constants, `Big` 70: more than the 64 that fit
/// into one word.
#[derive(Clone, Copy)]
struct Constant<const N: usize>(usize);

impl<const N: usize> Enum for Constant<N> {
    const CLASS: &'static str = if N == 6 {
        "JvmMaps$Small"
    } else {
        "JvmMaps$Big"
    };

    fn values() -> Vec<Self> {
        (0..N).map(Constant).collect()
    }

    fn ordinal(&self) -> i32 {
        self.0 as i32
    }

    fn name(&self) -> &'static str {
        const BIG: &str = "B0 B1 B2 B3 B4 B5 B6 B7 B8 B9 B10 B11 B12 B13 B14 B15 B16 B17 B18 \
            B19 B20 B21 B22 B23 B24 B25 B26 B27 B28 B29 B30 B31 B32 B33 B34 B35 B36 B37 B38 B39 \
            B40 B41 B42 B43 B44 B45 B46 B47 B48 B49 B50 B51 B52 B53 B54 B55 B56 B57 B58 B59 B60 \
            B61 B62 B63 B64 B65 B66 B67 B68 B69";
        let names = if N == 6 {
            "ONE TWO THREE FOUR FIVE SIX"
        } else {
            BIG
        };
        names.split_whitespace().nth(self.0).unwrap()
    }
}

#[test]
fn enum_maps_and_sets_match_the_jdk() {
    sweep(ENUM_SWEEP, |r, d| match r.below(2) {
        0 => enum_run::<6>(r, d, 1),
        _ => enum_run::<70>(r, d, 6),
    });
}

fn enum_run<const N: usize>(r: &mut Rng, d: &mut Digest, by: u64) {
    type K<const N: usize> = Constant<N>;
    let m: Map<K<N>, i32> = EnumMap::new();
    let s: Set<K<N>> = EnumSet::none_of();
    let kept: List<Entry<K<N>, i32>> = ArrayList::new();
    for step in 0..40 {
        let op = r.below(28);
        let constant = |r: &mut Rng| Constant::<N>(r.below(N as u64) as usize);
        let (x, y) = (constant(r), constant(r));
        let some = ArrayList::new();
        for _ in 0..r.below(5 * by) {
            some.add(constant(r));
        }
        let (map, set) = (m.clone(), s.clone());
        let side = Side::new(r.below(4) as i32, move || {
            map.put(x, step);
            set.add(x);
            map.remove(&y);
            set.remove(&y);
            Ok(())
        });
        let mut seen = String::new();
        // The runtime does not know what is left of an entry that an
        // iterator removed.
        if (8..=10).contains(&op) {
            kept.clear();
        }
        let got = call(|| {
            Ok(match op {
                0 => m.put(x, step).show(),
                1 => {
                    for e in &some {
                        m.put(e, step);
                    }
                    String::new()
                }
                2 => m.remove(&x).show(),
                3 => {
                    let has_value = m.contains_value(&(step - 2));
                    format!("{} {}{has_value}", m.get(&x).show(), m.contains_key(&y))
                }
                4 => m.merge(x, 1, |a, b| Ok(a.wrapping_add(b)))?.show(),
                5 => m.compute_if_absent(x, |_| Ok(step))?.show(),
                6 => {
                    let new = m.compute(x, |_, old| Ok(old.is_none().then_some(step)));
                    new?.show()
                }
                7 => {
                    for e in m.entry_set() {
                        seen += &format!("{e:?},");
                        side.tick()?;
                        if m.contains_key(&e.get_key()) {
                            e.set_value(e.get_value() + 1);
                        }
                        if x.0 % 2 == 0 {
                            kept.add(e);
                        }
                    }
                    String::new()
                }
                8 => {
                    m.key_set().remove_if(|k| Ok(k.0 % 3 == 0))?;
                    String::new()
                }
                9 => {
                    let old = vec![step - 1, step - 2, step - 3, step - 4];
                    m.values().retain_all(&arrays::as_list(&old.into()));
                    String::new()
                }
                10 => {
                    m.key_set().remove_all(&some);
                    String::new()
                }
                11 => {
                    let is_equal = EnumMap::from(&m)?.equals(&m);
                    let tree = TreeMap::from(&m);
                    let copy = EnumMap::from(&tree.clone().into())?;
                    let map: Map<K<N>, i32> = tree.into();
                    format!("{is_equal} {copy:?}{}", map.equals(&m))
                }
                12 => {
                    s.add_all(&some);
                    String::new()
                }
                13 => format!("{} {}", s.add(x), s.add(y)),
                14 => s.remove(&x).show(),
                15 => {
                    s.remove_all(&some);
                    String::new()
                }
                16 => {
                    s.retain_all(&some);
                    String::new()
                }
                17 => format!("{} {}", s.contains(&x), s.contains_all(&some)),
                18 => {
                    for e in &s {
                        seen += e.name();
                        seen += ",";
                        side.tick()?;
                    }
                    String::new()
                }
                19 => {
                    s.remove_if(|e| Ok(e.0 % 3 == 1))?;
                    String::new()
                }
                20 => {
                    s.add_all(&EnumSet::range(x, y)?);
                    String::new()
                }
                21 => {
                    let copy = EnumSet::copy_of(&some)?;
                    let tree: Set<K<N>> = TreeSet::from(&some).into();
                    format!("{copy:?} {:?}{}", EnumSet::of([x, y]), tree.equals(&copy))
                }
                22 => {
                    s.add_all(&EnumSet::all_of::<K<N>>());
                    s.size().show()
                }
                23 => {
                    match x.0 % 3 {
                        0 => s.clear(),
                        _ => m.clear(),
                    }
                    String::new()
                }
                24 => {
                    let changed = s.add_all(&m.key_set());
                    let queue = PriorityQueue::from(&some);
                    let mixed = HashSet::from(&some);
                    let is_equal = mixed.equals(&EnumSet::copy_of(&some)?);
                    format!("{changed} {queue:?}{is_equal}{}", mixed.contains_all(&s))
                }
                25 => {
                    kept.clear();
                    match x.0 % 3 {
                        0 => kept.add_all(&m.entry_set()),
                        _ => kept.add_all(&ArrayList::from(&m.entry_set())),
                    };
                    String::new()
                }
                26 => {
                    let it = m.entry_set().iterator();
                    let e = it.next()?;
                    kept.remove_if(|k| Ok(k.get_key().equals(&e.get_key())))?;
                    it.remove()?;
                    e.equals(&e).show()
                }
                _ => {
                    let mixed = HashSet::from(&some);
                    s.retain_all(&mixed);
                    let max = collections::max(&some)?;
                    let copy = EnumSet::copy_of(&mixed)?;
                    format!("{}{:?}{copy:?}", max.name(), TreeSet::from(&mixed))
                }
            })
        });
        let mut entries = String::new();
        for e in &kept {
            let is_there = m.contains_key(&e.get_key());
            entries += &if is_there {
                format!("{e:?}")
            } else {
                e.get_key().name().into()
            };
        }
        let (sizes, set) = ((m.size(), s.size()), format!("{s:?}{entries}"));
        d.add(&format!("{op}{got} {seen}{}{m:?}{}{set}", sizes.0, sizes.1));
    }
}
