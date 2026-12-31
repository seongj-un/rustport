//! The collections of the JVM runtime against JDK 25: the programs of
//! `JvmCollections.java`, step by step, and what they gave there
//! (`expected_collections.rs`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{Digest, Rng, Show, jvm, res};
use jvm::{
    Array, ArrayDeque, ArrayList, Collection, Comparator, Deque, Iterator, JString, LinkedList,
    List, Object, PriorityQueue, Queue, Random, Set, Stack, Throwable, ToCollection, TreeSet,
    arrays, collections,
};

#[path = "tests_asked.rs"]
mod asked;
#[path = "tests_cases.rs"]
mod cases;
#[path = "tests_held.rs"]
mod held;
#[path = "tests_itself.rs"]
mod itself;
#[path = "tests_maps.rs"]
mod maps;

include!("expected_collections.rs");

/// What a call gave, whichever way its exception took.
fn call<T: Show>(body: impl FnOnce() -> Result<T, Throwable>) -> String {
    res(jvm::attempt(body))
}

fn text(x: &impl Object) -> String {
    call(|| Ok(x.to_jstring()))
}

pub(super) fn sweep((start, runs, want): (u64, u32, u64), run: impl Fn(&mut Rng, &mut Digest)) {
    let (mut r, mut d) = (Rng(start), Digest::new());
    for _ in 0..runs {
        run(&mut r, &mut d);
    }
    assert_eq!(d.0, want, "of {runs} runs");
}

// ------------------------------------------------------------ elements

/// An `Integer`, which may be `null`.
type E = Option<i32>;

fn some(r: &mut Rng) -> E {
    let i = r.below(13) as i32;
    (i != 0).then_some(i)
}

fn somes(r: &mut Rng, most: u64) -> Vec<E> {
    let n = r.below(most + 1);
    (0..n).map(|_| some(r)).collect()
}

/// From one before the first index to one past the end.
fn index(r: &mut Rng, size: i32) -> i32 {
    r.below((size + 3) as u64) as i32 - 1
}

fn size_of<T: Object>(c: &impl ToCollection<T>) -> i32 {
    jvm::attempt(|| Ok(c.to_collection().size())).unwrap_or(3)
}

fn pick<T: Clone>(r: &mut Rng, from: &[T]) -> T {
    from[r.below(from.len() as u64) as usize].clone()
}

fn illegal_state(message: &str) -> Throwable {
    Throwable::new("java.lang.IllegalStateException", message)
}

/// Orders of `some`, most with elements that count as equal; `None` is the
/// `null` of `list.sort(null)`.
fn order(r: &mut Rng) -> Option<Comparator<E>> {
    let left = Cell::new(r.below(20) as i32);
    Some(match r.below(7) {
        0 => Comparator::nulls_first(&Comparator::natural_order()),
        1 => Comparator::nulls_last(&Comparator::reverse_order()),
        2 => Comparator::comparing(|x: E| Ok(x.map_or(0, |x| x % 4))),
        3 => Comparator::comparing_int(|x: E| Ok(x.map_or(0, |x| x % 3)))
            .then_comparing(&Comparator::nulls_last(&Comparator::natural_order()))
            .reversed(),
        4 => Comparator::natural_order(),
        5 => Comparator::new(move |a: E, b: E| {
            if left.replace(left.get() - 1) == 0 {
                return Err(illegal_state("compare"));
            }
            Ok(a.hash_code() - b.hash_code())
        }),
        _ => return None,
    })
}

/// What a callback does to a collection at one of its calls.
struct Side {
    left: Cell<i32>,
    what: Box<dyn Fn() -> Result<(), Throwable>>,
}

impl Side {
    fn new(left: i32, what: impl Fn() -> Result<(), Throwable> + 'static) -> Side {
        let left = Cell::new(left);
        Side {
            left,
            what: Box::new(what),
        }
    }

    fn tick(&self) -> Result<(), Throwable> {
        match self.left.replace(self.left.get() - 1) {
            0 => (self.what)(),
            _ => Ok(()),
        }
    }
}

// ------------------------------------------------------------- sorting

/// An element that counts and records how it is compared.
#[derive(Clone)]
struct Item {
    n: i32,
    kind: i32,
    calls: Rc<Cell<i32>>,
    log: Rc<Cell<i64>>,
}

impl Item {
    fn compare(&self, o: &Item) -> Result<i32, Throwable> {
        if self.calls.replace(self.calls.get() - 1) == 0 {
            return Err(illegal_state("compareTo"));
        }
        let log = self.log.get().wrapping_mul(31).wrapping_add(self.n.into());
        self.log.set(log.wrapping_mul(31).wrapping_add(o.n.into()));
        Ok(compare(self.kind, self.n, o.n))
    }
}

impl Object for Item {
    fn class_name(&self) -> &str {
        "JvmCollections$Item"
    }

    fn equals(&self, other: &Item) -> bool {
        self.n == other.n
    }

    fn hash_code(&self) -> i32 {
        self.n
    }

    fn to_jstring(&self) -> JString {
        self.n.to_jstring()
    }

    fn compare_to(&self, other: &Item) -> Option<i32> {
        use jvm::OrThrow;
        Some(self.compare(other).or_throw())
    }
}

/// The orders of the sort runs; from 3 on they break the rules.
fn compare(kind: i32, a: i32, b: i32) -> i32 {
    match kind {
        0 => (a >> 8).cmp(&(b >> 8)) as i32,
        1 => (a & 7) - (b & 7),
        2 => b.cmp(&a) as i32,
        3 => {
            if a > b {
                1
            } else {
                -1
            }
        }
        4 => {
            let mixed = a.wrapping_mul(31).wrapping_add(b);
            let mixed = mixed.wrapping_mul(0x9E37_79B9_u32 as i32);
            jvm::ushr(mixed, 30) - 1
        }
        _ => a
            .wrapping_mul(0x10001)
            .wrapping_sub(b.wrapping_mul(0x10001)),
    }
}

/// Numbers with some order in them.
fn numbers(r: &mut Rng) -> Vec<i32> {
    let most = pick(r, &[3, 10, 31, 32, 33, 70, 200, 700]);
    let n = r.below(most + 1) as usize;
    let mut a = Vec::with_capacity(n);
    let shape = r.below(6);
    let range = pick(r, &[4, 100, 100_000]);
    while a.len() < n {
        let run = r.below(if shape == 0 { 2 } else { 60 }) + 1;
        let mut from = r.below(range) as i32;
        let step = match shape {
            1 => 1,
            2 => -1,
            _ => r.below(3) as i32 - 1,
        };
        for _ in 0..run {
            if a.len() == n {
                break;
            }
            from += step * r.below(4) as i32;
            a.push(from << if shape == 5 { 8 } else { 4 });
        }
    }
    a
}

#[test]
fn sorting_takes_the_steps_of_the_jdk() {
    sweep(SORT_SWEEP, |r, d| {
        let a = numbers(r);
        let n = a.len() as i32;
        let kind = pick(r, &[0, 1, 2, 3, 4, 4, 5]);
        let calls = match r.below(4) {
            0 => r.below(a.len() as u64 * 3 + 1) as i32,
            _ => -1,
        };
        let (calls, log) = (Rc::new(Cell::new(calls)), Rc::new(Cell::new(0)));
        let item = |n: &i32| Item {
            n: *n,
            kind,
            calls: calls.clone(),
            log: log.clone(),
        };
        let array: Array<Item> = a.iter().map(item).collect();
        let items = ArrayList::from(&arrays::as_list(&array));
        let by = Comparator::new(|x: Item, y: Item| x.compare(&y));
        let (from, to) = (index(r, n), index(r, n));
        let list = LinkedList::from(&items);
        let vector: List<Item> = Stack::new().into();
        vector.add_all(&items);
        let op = r.below(9);
        let got = call(|| {
            match op {
                0 => items.sort(&by),
                1 => items.sort_natural(),
                2 => collections::sort(&items),
                3 => collections::sort_with(&list, &by),
                4 => vector.sort(&by),
                5 => arrays::sort(&array),
                6 => arrays::sort_with(&array, &by),
                7 => arrays::sort_range(&array, from, to)?,
                _ => items.sub_list(from.max(0), n)?.sort(&by),
            }
            Ok("")
        });
        d.add(&format!(
            "{op}{got} {:x} {items:?}{list:?}{vector:?}{}",
            log.get(),
            arrays::to_string(&array)
        ));
    });
}

// -------------------------------------------------------------- arrays

#[test]
fn arrays_match_the_jdk() {
    sweep(ARRAY_SWEEP, |r, d| {
        let a: Array<E> = somes(r, 8).into();
        let b: Array<E> = match r.below(3) {
            0 => a.clone_array(),
            _ => somes(r, 8).into(),
        };
        let n = r.below(6);
        let c: Array<i32> = (0..n).map(|_| r.below(9) as i32).collect();
        let n = r.below(5);
        let e: Array<f64> = (0..n)
            .map(|_| pick(r, &[0.0, -0.0, 1.5, f64::NAN, -2.0]))
            .collect();
        let x = some(r);
        let (i, k) = (index(r, a.length()), index(r, a.length()));
        let rows = Array::of([c.clone(), c.clone_array(), Array::of([r.below(9) as i32])]);
        let text = arrays::to_string::<E>;
        for op in 0..22 {
            let got = call(|| {
                Ok(match op {
                    0 => text(&a).show(),
                    1 => arrays::hash_code(&a).show(),
                    2 => arrays::equals(&a, &b).show(),
                    3 => text(&arrays::copy_of(&a, i)?).show(),
                    4 => text(&arrays::copy_of_range(&a, i, k)?).show(),
                    5 => arrays::to_string(&arrays::copy_of(&c, k)?).show(),
                    6 => arrays::to_string(&arrays::copy_of_range(&c, k, i)?).show(),
                    7 => {
                        arrays::fill_range(&b, i, k, x)?;
                        String::new()
                    }
                    8 => {
                        arrays::fill(&b, x);
                        String::new()
                    }
                    9 => {
                        arrays::sort(&b);
                        String::new()
                    }
                    10 => arrays::binary_search(&a, &x).show(),
                    11 => {
                        arrays::sort(&c);
                        arrays::binary_search(&c, &k).show()
                    }
                    12 => {
                        arrays::sort(&e);
                        format!("{}{}", arrays::to_string(&e), arrays::hash_code(&e))
                    }
                    13 => {
                        let empty = || Array::of([]);
                        let deep = Array::of([rows.clone(), empty(), Array::of([Array::of([])])]);
                        format!(
                            "{}{}",
                            arrays::deep_to_string(&rows),
                            arrays::deep_to_string(&deep)
                        )
                    }
                    14 => {
                        let other = Array::of([c.clone(), c.clone_array(), Array::of([4])]);
                        format!(
                            "{} {}",
                            arrays::deep_equals(&rows, &other),
                            arrays::equals(&rows, &rows.clone_array())
                        )
                    }
                    15 => {
                        arrays::set_all(&b, |j| Ok((j != k).then_some(j * j)))?;
                        String::new()
                    }
                    16 => a.get(i)?.show(),
                    17 => {
                        a.set(k, x)?;
                        String::new()
                    }
                    18 => Array::<i64>::new(i)?.length().show(),
                    19 => Array::<i32>::new_2d(i, k)?.length().show(),
                    20 => arrays::deep_to_string(&Array::<bool>::new_2d(k, i)?).show(),
                    _ => {
                        arrays::sort_range(&c, k, i)?;
                        String::new()
                    }
                })
            });
            let state = [text(&a), text(&b), arrays::to_string(&c)];
            d.add(&format!("{op}{got} {}", jvm::JString::join("", state)));
        }
    });
}

// --------------------------------------------------------------- lists

type L = List<E>;

/// A new list, or a view of one there is.
fn new_list(r: &mut Rng, vars: &[L]) -> Result<L, Throwable> {
    let v = pick(r, vars);
    let s = arrays::as_list(&somes(r, 9).into());
    let x = some(r);
    let (a, b) = (index(r, size_of(&v)), index(r, size_of(&v)));
    let n = r.below(6) as i32 - 1;
    Ok(match r.below(22) {
        0 => ArrayList::new(),
        1 | 2 => ArrayList::from(&s),
        3 | 4 => LinkedList::from(&s).into(),
        5 => {
            let stack = Stack::new();
            stack.add_all(&s);
            stack.into()
        }
        6 => s,
        7 => List::of(&s),
        8 => List::copy_of(&v),
        9 => collections::unmodifiable_list(&v),
        10..=13 => v.sub_list(a, b)?,
        14 => v.sub_list(0, v.size())?,
        15 => v.reversed(),
        16 => collections::n_copies(n, x)?,
        17 if n == 0 => collections::empty_list(),
        17 => collections::singleton_list(x),
        18 => ArrayList::from(&v),
        19 => {
            let list = ArrayList::with_capacity(n)?;
            list.add_all(&s);
            list
        }
        20 => {
            let list = ArrayList::from(&s);
            list.remove_if(|y| Ok(y.is_none()))?;
            List::copy_of(&list)
        }
        _ => {
            let list = ArrayList::new();
            for y in &s {
                list.add(y);
            }
            list
        }
    })
}

/// A change of a list for a callback.
fn list_side(r: &mut Rng, vars: &[L]) -> Side {
    let v = pick(r, vars);
    let x = some(r);
    let op = r.below(8);
    let left = match r.below(3) {
        0 => r.below(5) as i32,
        _ => -1,
    };
    Side::new(left, move || {
        match op {
            0 | 1 => {
                v.add(x);
            }
            2 => v.add_at(0, x)?,
            3 => {
                v.remove_at(0)?;
            }
            4 => {
                v.remove_at(v.size() - 1)?;
            }
            5 => v.clear(),
            6 => {
                v.set(0, x)?;
            }
            _ => return Err(illegal_state("callback")),
        }
        Ok(())
    })
}

#[test]
fn lists_match_the_jdk() {
    sweep(LIST_SWEEP, |r, d| {
        let mut vars: Vec<L> = vec![
            ArrayList::from(&arrays::as_list(&somes(r, 6).into())),
            LinkedList::from(&arrays::as_list(&somes(r, 6).into())).into(),
            ArrayList::new(),
        ];
        let mut its = vec![vars[0].iterator(), vars[1].iterator()];
        for _ in 0..50 {
            let mut line = list_step(r, &mut vars, &mut its);
            for v in &vars {
                line += " ";
                line += &text(v);
            }
            d.add(&line);
        }
    });
}

fn list_step(r: &mut Rng, vars: &mut [L], its: &mut [Iterator<E>]) -> String {
    let at = r.below(vars.len() as u64) as usize;
    let which = r.below(its.len() as u64) as usize;
    let l = vars[at].clone();
    let other = pick(r, vars);
    let size = size_of(&l);
    let mut op = r.below(48);
    if size > 30 {
        op = 21;
    }
    let (i, k) = (index(r, size), index(r, size));
    let rest = r.below(4) as i32;
    let x = some(r);
    let side = list_side(r, vars);
    let seen = RefCell::new(String::new());
    let see = |y: E| {
        *seen.borrow_mut() += &(y.show() + ",");
        side.tick()
    };
    let got = call(|| {
        let mut done = String::new();
        match op {
            0 | 1 => done = l.add(x).show(),
            2 => l.add_at(i, x)?,
            3 => done = l.add_all(&other).show(),
            4 => done = l.add_all_at(i, &other)?.show(),
            5 => done = l.get(i)?.show(),
            6 => done = l.set(i, x)?.show(),
            7 | 8 => done = l.remove_at(i)?.show(),
            9 => done = l.remove(&x).show(),
            10 => {
                let (first, last) = (l.index_of(&x), l.last_index_of(&x));
                done = format!("{first} {last} {}", l.contains(&x));
            }
            11 => done = l.contains_all(&other).show(),
            12 => done = l.remove_all(&other).show(),
            13 => done = l.retain_all(&other).show(),
            14..=16 => {
                let removed = l.remove_if(|y| {
                    see(y)?;
                    Ok(y.map_or(rest == 0, |y| y % 4 == rest))
                });
                done = removed?.show();
            }
            17 | 18 => l.replace_all(|y| {
                see(y)?;
                Ok(y.map(|y| y % 12 + 1))
            })?,
            19 | 20 => l.for_each(see)?,
            21 => l.clear(),
            22 | 23 => match order(r) {
                Some(by) => l.sort(&by),
                None => l.sort_natural(),
            },
            24 => {
                let (empty, size, hash) = (l.is_empty(), l.size(), l.hash_code());
                let equal = l.equals(&other);
                done = format!("{empty} {size} {hash} {equal} {}", other.equals(&l));
            }
            25 => done = l.get_first()?.show(),
            26 => done = l.get_last()?.show(),
            27 => done = l.remove_first()?.show(),
            28 => done = l.remove_last()?.show(),
            29 => l.add_first(x),
            30 => l.add_last(x),
            31 | 32 => {
                for y in &l {
                    see(y)?;
                }
            }
            33 => {
                let array = l.to_array();
                done = format!("{} {}", array.length(), arrays::to_string(&array));
            }
            34 => collections::reverse(&l),
            35 => collections::swap(&l, i, k)?,
            36 => collections::fill(&l, x),
            37 => collections::shuffle(&l, &Random::new(rest.into())),
            38 => {
                let count = collections::frequency(&l, &x);
                done = format!("{count} {}", collections::disjoint(&l, &other));
            }
            39 => {
                let max = collections::max(&l)?;
                done = format!("{} {}", max.show(), collections::min(&l)?.show());
            }
            40 => {
                done = match order(r) {
                    Some(by) => collections::max_with(&l, &by),
                    None => collections::max(&l),
                }?
                .show();
            }
            41 => {
                done = match order(r) {
                    Some(by) => collections::min_with(&l, &by),
                    None => collections::min(&l),
                }?
                .show();
            }
            42 => done = collections::binary_search(&l, &x).show(),
            43 => {
                let by = Comparator::nulls_first(&Comparator::natural_order());
                done = collections::binary_search_with(&l, &x, &by).show();
            }
            44 => done = collections::add_all(&l, [x, Some(7), x]).show(),
            45 => collections::sort(&l),
            46 => done = l.same(&other).show(),
            _ => done = format!("{} {}", l.index_of(&None), l.contains(&None)),
        }
        Ok(done)
    });
    let mut line = format!("{op}{got} {}", seen.borrow());
    if r.below(3) == 0 {
        line += " new";
        line += &call(|| {
            vars[at] = new_list(r, vars)?;
            Ok("")
        });
    }
    if r.below(4) == 0 {
        line += " it";
        line += &call(|| {
            its[which] = vars[at].iterator();
            Ok("")
        });
    }
    for _ in 0..r.below(3) {
        let what = r.below(5);
        let it = &its[which];
        line += &format!(" it{what}");
        line += &call(|| {
            Ok(match what {
                0 => it.has_next().show(),
                1 => {
                    it.remove()?;
                    String::new()
                }
                _ => it.next()?.show(),
            })
        });
    }
    line
}

// ------------------------------------------- deques, stacks and queues

/// Any collection, by its own handle.
#[derive(Clone)]
enum C {
    List(L),
    Deque(Deque<E>),
    Stack(Stack<E>),
    Queue(Queue<E>),
    Set(Set<E>),
    Tree(TreeSet<E>),
    /// One of `Collections.unmodifiableSortedSet`, which is no
    /// `NavigableSet`.
    Sorted(TreeSet<E>),
    Other(Collection<E>),
}

impl C {
    fn all(&self) -> Collection<E> {
        match self {
            C::List(c) => c.to_collection(),
            C::Deque(c) => c.to_collection(),
            C::Stack(c) => c.to_collection(),
            C::Queue(c) => c.to_collection(),
            C::Set(c) => c.to_collection(),
            C::Tree(c) | C::Sorted(c) => c.to_collection(),
            C::Other(c) => c.clone(),
        }
    }
}

fn new_deque(r: &mut Rng, vars: &[C]) -> Result<C, Throwable> {
    let v = pick(r, vars).all();
    let s = ArrayList::from(&arrays::as_list(&somes(r, 9).into()));
    let n = r.below(20) as i32 - 1;
    if r.below(3) > 0 {
        s.remove_if(|y| Ok(y.is_none()))?;
    }
    Ok(match r.below(8) {
        0 => C::Deque(ArrayDeque::new()),
        1 => C::Deque(ArrayDeque::from(&s)),
        2 => C::Deque(ArrayDeque::from(&v)),
        3 => {
            let deque = ArrayDeque::with_capacity(n);
            deque.add_all(&s);
            C::Deque(deque)
        }
        4 => C::Deque(LinkedList::from(&s).into()),
        5 => C::Deque(LinkedList::from(&v).into()),
        6 => {
            let stack = Stack::new();
            stack.add_all(&s);
            C::Stack(stack)
        }
        _ => C::List(s),
    })
}

/// A change of any collection for a callback.
fn change(r: &mut Rng, vars: &[C]) -> Side {
    let v = pick(r, vars).all();
    let many = arrays::as_list(&somes(r, 20).into());
    let x = some(r);
    let op = r.below(7);
    let left = match r.below(3) {
        0 => r.below(5) as i32,
        _ => -1,
    };
    Side::new(left, move || {
        match op {
            0 | 1 => {
                v.add(x);
            }
            2 => {
                v.add_all(&many);
            }
            3 => {
                v.remove(&x);
            }
            4 => v.clear(),
            5 => {
                v.remove_if(|y| Ok(y.is_some_and(|y| y % 2 == 0)))?;
            }
            _ => return Err(illegal_state("callback")),
        }
        Ok(())
    })
}

/// Steps on collections: of their own kind, of all kinds, and of their
/// iterators.
fn run_collections(
    r: &mut Rng,
    d: &mut Digest,
    mut vars: Vec<C>,
    make: impl Fn(&mut Rng, &[C]) -> Result<C, Throwable>,
    own: impl Fn(&mut Rng, &C) -> String,
) {
    let mut its = [vars[0].all().iterator(), vars[1].all().iterator()];
    // An iterator of an ArrayDeque does not see that its element is gone:
    // remove() breaks the deque then.
    let is_blind = |v: &C| v.all().class_name() == "java.util.ArrayDeque";
    let mut blind = [is_blind(&vars[0]), is_blind(&vars[1])];
    for _ in 0..50 {
        let at = r.below(vars.len() as u64) as usize;
        let which = r.below(its.len() as u64) as usize;
        let c = vars[at].clone();
        let mut line = match r.below(2) {
            0 => own(r, &c),
            _ => collection_step(r, &c.all(), &vars),
        };
        if r.below(3) == 0 {
            line += " new";
            line += &call(|| {
                vars[at] = make(r, &vars)?;
                Ok(vars[at].all().class_name().to_string())
            });
        }
        if r.below(3) == 0 {
            let back = r.below(3) == 0;
            line += " it";
            line += &call(|| {
                blind[which] = is_blind(&vars[at]);
                its[which] = match &vars[at] {
                    C::Deque(deque) if back => deque.descending_iterator(),
                    v => v.all().iterator(),
                };
                Ok("")
            });
        }
        let mut moved = false;
        for _ in 0..r.below(4) {
            let what = match r.below(5) {
                1 if blind[which] && !moved => 2,
                op => op,
            };
            let got = step_iterator(what, &its[which]);
            moved |= what > 1 && !got.starts_with('!');
            line += &format!(" it{what}{got}");
        }
        for v in &vars {
            line += " ";
            line += &text(&v.all());
        }
        d.add(&line);
    }
}

fn step_iterator(what: u64, it: &Iterator<E>) -> String {
    call(|| {
        Ok(match what {
            0 => it.has_next().show(),
            1 => {
                it.remove()?;
                String::new()
            }
            _ => it.next()?.show(),
        })
    })
}

fn collection_step(r: &mut Rng, c: &Collection<E>, vars: &[C]) -> String {
    let other = pick(r, vars).all();
    let op = if size_of(c) > 40 { 0 } else { r.below(18) };
    let rest = r.below(4) as i32;
    let x = some(r);
    let side = change(r, vars);
    let seen = RefCell::new(String::new());
    let see = |y: E| {
        *seen.borrow_mut() += &(y.show() + ",");
        side.tick()
    };
    let got = call(|| {
        let mut done = String::new();
        match op {
            0 => c.clear(),
            1 => done = c.add(x).show(),
            2 | 3 => done = c.add_all(&other).show(),
            4 => done = c.remove(&x).show(),
            5 => done = c.contains(&x).show(),
            6 => done = c.contains_all(&other).show(),
            7 => done = c.remove_all(&other).show(),
            8 => done = c.retain_all(&other).show(),
            9..=11 => {
                let removed = c.remove_if(|y| {
                    see(y)?;
                    Ok(y.map_or(rest == 0, |y| y % 4 == rest))
                });
                done = removed?.show();
            }
            12 | 13 => c.for_each(see)?,
            14 | 15 => {
                for y in c {
                    see(y)?;
                }
            }
            16 => {
                let array = arrays::to_string(&c.to_array());
                done = format!("{array}{}{}", c.size(), c.is_empty());
            }
            _ => done = format!("{} {}", c.equals(&other), collections::frequency(c, &x)),
        }
        Ok(done)
    });
    format!("c{op}{got} {}", seen.borrow())
}

/// What a method that takes an element gave.
fn taken(x: Result<E, Throwable>) -> Result<String, Throwable> {
    x.map(Show::show)
}

/// `null` for no element and for an element that is `null`.
fn maybe(x: Option<E>) -> Result<String, Throwable> {
    Ok(x.flatten().show())
}

/// Nothing, of a method that gives nothing.
fn quiet(call: impl FnOnce()) -> Result<String, Throwable> {
    call();
    Ok(String::new())
}

fn deque_step(r: &mut Rng, q: &Deque<E>) -> String {
    let op = r.below(23);
    let x = some(r);
    let got = call(|| match op {
        0 => Ok(q.offer(x).show()),
        1 | 2 => quiet(|| q.push(x)),
        3 => quiet(|| q.add_first(x)),
        4 | 5 => quiet(|| q.add_last(x)),
        6 => Ok(q.offer_first(x).show()),
        7 => Ok(q.offer_last(x).show()),
        8 => maybe(q.poll()),
        9 => maybe(q.poll_first()),
        10 | 11 => maybe(q.poll_last()),
        12 => maybe(q.peek()),
        13 => maybe(q.peek_first()),
        14 => maybe(q.peek_last()),
        15 => taken(q.remove_head()),
        16 => taken(q.element()),
        17 => taken(q.pop()),
        18 => taken(q.remove_first()),
        19 => taken(q.remove_last()),
        20 => taken(q.get_first()),
        21 => taken(q.get_last()),
        _ => Ok(q.contains(&x).show()),
    });
    format!("d{op}{got}")
}

fn stack_step(r: &mut Rng, s: &Stack<E>) -> String {
    let op = r.below(8);
    let x = some(r);
    let got = call(|| match op {
        0..=2 => {
            s.push(x);
            Ok(x.show())
        }
        3 | 4 => taken(s.pop()),
        5 => taken(s.peek()),
        6 => Ok(s.empty().show()),
        _ => Ok(s.search(&x).show()),
    });
    format!("s{op}{got}")
}

#[test]
fn deques_and_stacks_match_the_jdk() {
    sweep(DEQUE_SWEEP, |r, d| {
        let vars = vec![
            C::Deque(ArrayDeque::new()),
            C::Deque(LinkedList::from(&arrays::as_list(&somes(r, 6).into())).into()),
            C::Stack(Stack::new()),
        ];
        run_collections(r, d, vars, new_deque, |r, c| match c {
            C::Deque(q) => deque_step(r, q),
            C::Stack(s) => stack_step(r, s),
            _ => String::new(),
        });
    });
}

fn new_queue(r: &mut Rng, vars: &[C]) -> Result<C, Throwable> {
    let v = pick(r, vars).all();
    let s = ArrayList::from(&arrays::as_list(&somes(r, 20).into()));
    let n = r.below(20) as i32 - 1;
    if r.below(4) > 0 {
        s.remove_if(|y| Ok(y.is_none()))?;
    }
    let by = order(r);
    Ok(match r.below(7) {
        0 => C::Queue(PriorityQueue::new()),
        1 => C::Queue(PriorityQueue::from(&s)),
        2 => C::Queue(PriorityQueue::from(&v)),
        3 => C::Queue(PriorityQueue::with_capacity(n)?),
        4 => {
            let queue = empty_queue(by);
            queue.add_all(&s);
            C::Queue(queue)
        }
        5 => {
            let queue = match by {
                Some(by) => PriorityQueue::with_capacity_and_comparator(n, &by)?,
                None => PriorityQueue::with_capacity(n)?,
            };
            queue.add_all(&s);
            C::Queue(queue)
        }
        _ => C::List(s),
    })
}

/// `new PriorityQueue<>(by)`, also for `null`.
fn empty_queue(by: Option<Comparator<E>>) -> Queue<E> {
    by.map_or_else(PriorityQueue::new, |by| PriorityQueue::with_comparator(&by))
}

#[test]
fn priority_queues_match_the_jdk() {
    sweep(QUEUE_SWEEP, |r, d| {
        let vars = vec![
            C::Queue(PriorityQueue::new()),
            C::Queue(empty_queue(order(r))),
            C::List(ArrayList::new()),
        ];
        run_collections(r, d, vars, new_queue, |r, c| {
            let C::Queue(q) = c else {
                return String::new();
            };
            let op = r.below(9);
            let x = some(r);
            let got = call(|| match op {
                0..=2 => Ok(q.offer(x).show()),
                3 | 4 => maybe(q.poll()),
                5 => maybe(q.peek()),
                6 => taken(q.remove_head()),
                7 => taken(q.element()),
                _ => Ok(q.add(x).show()),
            });
            format!("q{op}{got}")
        });
    });
}
