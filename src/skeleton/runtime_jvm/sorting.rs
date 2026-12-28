//! The stable sort of `List.sort`, `Collections.sort` and `Arrays.sort`: a
//! merge sort that starts from the runs the elements already have.
//!
//! It takes the steps the JDK takes, comparison by comparison. So it moves
//! the elements to the same places when the comparator breaks its rules or
//! throws, and finds the same broken ones ("Comparison method violates its
//! general contract!").

use std::cell::RefCell;
use std::collections::VecDeque;

use super::comparator::natural;
use super::exceptions::illegal_argument;
use super::{Comparator, Object, throw};

/// The places that are sorted. The comparator may look at them, so nothing
/// is borrowed but in these calls.
pub(super) trait Places<T> {
    fn at(&self, i: usize) -> T;

    fn put(&self, i: usize, x: T);
}

macro_rules! places {
    ($($cell:ty),*) => {$(
        impl<T: Clone> Places<T> for RefCell<$cell> {
            fn at(&self, i: usize) -> T {
                self.borrow()[i].clone()
            }

            fn put(&self, i: usize, x: T) {
                self.borrow_mut()[i] = x;
            }
        }
    )*};
}

places!(Vec<T>, VecDeque<T>);

/// Sorts the places `from..to`, in natural order without a comparator, and
/// calls `watch` after each comparison that runs code of the program.
pub(super) fn sort<T: Object>(
    places: &impl Places<T>,
    from: usize,
    to: usize,
    by: Option<&Comparator<T>>,
    watch: &dyn Fn(),
) {
    let is_natural = by.is_none_or(Comparator::is_natural);
    if T::PLAIN && is_natural && (from..to).all(|i| !places.at(i).is_null()) {
        // No one sees how these are compared.
        let mut sorted: Vec<T> = (from..to).map(|i| places.at(i)).collect();
        sorted.sort_by(|a, b| natural(a, b, "").cmp(&0));
        for (i, x) in (from..).zip(sorted) {
            places.put(i, x);
        }
        return;
    }
    match by {
        Some(by) => sort_by(places, from, to, &|a, b, _| {
            let order = by.compare(a, b);
            watch();
            order
        }),
        None => sort_by(places, from, to, &|a, b, receiver| {
            let order = natural(a, b, receiver);
            watch();
            order
        }),
    }
}

/// Fewer elements than this are sorted by insertion alone.
const MIN_MERGE: usize = 32;

/// So many elements in a row from one of two runs start the search for
/// where its next stretch ends.
const MIN_GALLOP: i32 = 7;

/// Compares two elements. The text is how the JDK calls the first in the
/// message about a `null`.
type Order<'a, T> = dyn Fn(&T, &T, &str) -> i32 + 'a;

fn sort_by<T: Clone>(places: &impl Places<T>, from: usize, to: usize, order: &Order<'_, T>) {
    let mut sort = Sort {
        places,
        order,
        min_gallop: MIN_GALLOP,
        runs: Vec::new(),
    };
    let (mut at, mut left) = (from, to - from);
    if left < 2 {
        return;
    }
    if left < MIN_MERGE {
        let sorted = sort.run(at, to);
        return sort.insert(at, to, at + sorted);
    }
    let shortest = shortest_run(left);
    while left > 0 {
        let mut length = sort.run(at, to);
        if length < shortest {
            let longer = left.min(shortest);
            sort.insert(at, at + longer, at + length);
            length = longer;
        }
        sort.runs.push((at, length));
        sort.merge_some();
        at += length;
        left -= length;
    }
    sort.merge_all();
}

/// A length from 16 to 32 that cuts `n` into a power of two of runs, or a
/// few less.
fn shortest_run(mut n: usize) -> usize {
    let mut odd = 0;
    while n >= MIN_MERGE {
        odd |= n & 1;
        n >>= 1;
    }
    n + odd
}

struct Sort<'a, T, P> {
    places: &'a P,
    order: &'a Order<'a, T>,
    min_gallop: i32,
    /// Where the runs that wait to be merged start, and their lengths.
    runs: Vec<(usize, usize)>,
}

impl<T: Clone, P: Places<T>> Sort<'_, T, P> {
    fn compare(&self, a: &T, b: &T) -> i32 {
        (self.order)(a, b, "")
    }

    /// The length of the run at `from`. One that goes strictly down is
    /// turned round.
    fn run(&self, from: usize, to: usize) -> usize {
        let mut end = from + 1;
        if end == to {
            return 1;
        }
        let next = |end: usize| {
            let (a, b) = (self.places.at(end), self.places.at(end - 1));
            (self.order)(&a, &b, "\"a[runHi]\"") < 0
        };
        let down = next(end);
        end += 1;
        while end < to && next(end) == down {
            end += 1;
        }
        if down {
            let (mut low, mut high) = (from, end - 1);
            while low < high {
                let x = self.places.at(low);
                self.places.put(low, self.places.at(high));
                self.places.put(high, x);
                low += 1;
                high -= 1;
            }
        }
        end - from
    }

    /// Puts the elements from `start` on, one by one, where they belong
    /// among those before them, which are sorted.
    fn insert(&self, from: usize, to: usize, start: usize) {
        for at in start.max(from + 1)..to {
            let x = self.places.at(at);
            let (mut low, mut high) = (from, at);
            while low < high {
                let middle = (low + high) / 2;
                if (self.order)(&x, &self.places.at(middle), "\"pivot\"") < 0 {
                    high = middle;
                } else {
                    low = middle + 1;
                }
            }
            self.copy(low, low + 1, at - low);
            self.places.put(low, x);
        }
    }

    /// Copies `count` places from `from` to `to`, which may overlap.
    fn copy(&self, from: usize, to: usize, count: usize) {
        let one = |i: usize| self.places.put(to + i, self.places.at(from + i));
        if to <= from {
            (0..count).for_each(one);
        } else {
            (0..count).rev().for_each(one);
        }
    }

    fn copy_in(&self, from: &[T], to: usize) {
        for (i, x) in (to..).zip(from) {
            self.places.put(i, x.clone());
        }
    }

    /// Merges until each run is longer than the next one, and than the next
    /// two together.
    fn merge_some(&mut self) {
        let length = |sort: &Self, i: usize| sort.runs[i].1;
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if n > 0 && length(self, n - 1) <= length(self, n) + length(self, n + 1)
                || n > 1 && length(self, n - 2) <= length(self, n) + length(self, n - 1)
            {
                if length(self, n - 1) < length(self, n + 1) {
                    n -= 1;
                }
            } else if length(self, n) > length(self, n + 1) {
                return;
            }
            self.merge(n);
        }
    }

    fn merge_all(&mut self) {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if n > 0 && self.runs[n - 1].1 < self.runs[n + 1].1 {
                n -= 1;
            }
            self.merge(n);
        }
    }

    /// Merges run `n` and the one after it.
    fn merge(&mut self, n: usize) {
        let (mut start1, mut length1) = self.runs[n];
        let (start2, mut length2) = self.runs.remove(n + 1);
        self.runs[n].1 += length2;
        // What is in its place already at both ends.
        let first2 = self.places.at(start2);
        let kept = self.gallop(&first2, |i| self.places.at(start1 + i), length1, 0, true);
        start1 += kept;
        length1 -= kept;
        if length1 == 0 {
            return;
        }
        let last1 = self.places.at(start1 + length1 - 1);
        let in_two = |i| self.places.at(start2 + i);
        length2 = self.gallop(&last1, in_two, length2, length2 - 1, false);
        if length2 == 0 {
            return;
        }
        if length1 <= length2 {
            self.merge_up(start1, length1, start2, length2);
        } else {
            self.merge_down(start1, length1, start2, length2);
        }
    }

    /// Where `x` belongs in the sorted elements that `at` gives: `after`
    /// those equal to it, or before them. It starts at `hint` and doubles
    /// its steps from there.
    fn gallop(
        &self,
        x: &T,
        at: impl Fn(usize) -> T,
        length: usize,
        hint: usize,
        after: bool,
    ) -> usize {
        let beyond = |i: usize| {
            let order = self.compare(x, &at(i));
            order > 0 || after && order == 0
        };
        // `x` is beyond `low - 1` and not beyond `high`.
        let (mut near, mut far) = (0, 1);
        let (mut low, mut high);
        if beyond(hint) {
            let most = length - hint;
            while far < most && beyond(hint + far) {
                near = far;
                far = far * 2 + 1;
            }
            low = hint + near + 1;
            high = hint + far.min(most);
        } else {
            let most = hint + 1;
            while far < most && !beyond(hint - far) {
                near = far;
                far = far * 2 + 1;
            }
            low = hint + 1 - far.min(most);
            high = hint - near;
        }
        while low < high {
            let middle = low + (high - low) / 2;
            if beyond(middle) {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        high
    }

    /// Merges two runs from the front, with the first one, the shorter, out
    /// of the way.
    fn merge_up(&mut self, start1: usize, length1: usize, start2: usize, length2: usize) {
        let one: Vec<T> = (0..length1).map(|i| self.places.at(start1 + i)).collect();
        // The next of each run, how many are left, and where they go.
        let (mut at1, mut left1) = (0, length1);
        let (mut at2, mut left2) = (start2 + 1, length2 - 1);
        let mut to = start1 + 1;
        self.places.put(start1, self.places.at(start2));
        let mut min_gallop = self.min_gallop;
        let merged_all = left2 == 0 || left1 == 1;
        'merge: loop {
            if merged_all {
                break;
            }
            let (mut wins1, mut wins2) = (0, 0);
            while wins1.max(wins2) < min_gallop {
                if self.compare(&self.places.at(at2), &one[at1]) < 0 {
                    self.places.put(to, self.places.at(at2));
                    (to, at2, left2) = (to + 1, at2 + 1, left2 - 1);
                    (wins1, wins2) = (0, wins2 + 1);
                    if left2 == 0 {
                        break 'merge;
                    }
                } else {
                    self.places.put(to, one[at1].clone());
                    (to, at1, left1) = (to + 1, at1 + 1, left1 - 1);
                    (wins1, wins2) = (wins1 + 1, 0);
                    if left1 == 1 {
                        break 'merge;
                    }
                }
            }
            loop {
                let next2 = self.places.at(at2);
                let count1 = self.gallop(&next2, |i| one[at1 + i].clone(), left1, 0, true);
                self.copy_in(&one[at1..at1 + count1], to);
                (to, at1, left1) = (to + count1, at1 + count1, left1 - count1);
                if count1 > 0 && left1 <= 1 {
                    break 'merge;
                }
                self.places.put(to, self.places.at(at2));
                (to, at2, left2) = (to + 1, at2 + 1, left2 - 1);
                if left2 == 0 {
                    break 'merge;
                }
                let in_two = |i| self.places.at(at2 + i);
                let count2 = self.gallop(&one[at1], in_two, left2, 0, false);
                self.copy(at2, to, count2);
                (to, at2, left2) = (to + count2, at2 + count2, left2 - count2);
                if left2 == 0 {
                    break 'merge;
                }
                self.places.put(to, one[at1].clone());
                (to, at1, left1) = (to + 1, at1 + 1, left1 - 1);
                if left1 == 1 {
                    break 'merge;
                }
                min_gallop -= 1;
                if (count1.max(count2) as i32) < MIN_GALLOP {
                    break;
                }
            }
            min_gallop = min_gallop.max(0) + 2;
        }
        if !merged_all {
            self.min_gallop = min_gallop.max(1);
        }
        if left1 == 1 && left2 > 0 {
            // The last of the first run is the greatest of all.
            self.copy(at2, to, left2);
            self.places.put(to + left2, one[at1].clone());
        } else if left1 == 0 {
            broken_rules();
        } else {
            self.copy_in(&one[at1..at1 + left1], to);
        }
    }

    /// Merges two runs from the back, with the second one, the shorter, out
    /// of the way.
    fn merge_down(&mut self, start1: usize, length1: usize, start2: usize, length2: usize) {
        let two: Vec<T> = (0..length2).map(|i| self.places.at(start2 + i)).collect();
        // How many of each run are left, which are its first. What is
        // merged goes to the end of `start1..start1 + left1 + left2`.
        let (mut left1, mut left2) = (length1, length2);
        let take1 = |left1: &mut usize, left2: usize| {
            *left1 -= 1;
            let x = self.places.at(start1 + *left1);
            self.places.put(start1 + *left1 + left2, x);
        };
        let take2 = |left1: usize, left2: &mut usize| {
            *left2 -= 1;
            self.places
                .put(start1 + left1 + *left2, two[*left2].clone());
        };
        take1(&mut left1, left2);
        let mut min_gallop = self.min_gallop;
        let merged_all = left1 == 0 || left2 == 1;
        'merge: loop {
            if merged_all {
                break;
            }
            let (mut wins1, mut wins2) = (0, 0);
            while wins1.max(wins2) < min_gallop {
                if self.compare(&two[left2 - 1], &self.places.at(start1 + left1 - 1)) < 0 {
                    take1(&mut left1, left2);
                    (wins1, wins2) = (wins1 + 1, 0);
                    if left1 == 0 {
                        break 'merge;
                    }
                } else {
                    take2(left1, &mut left2);
                    (wins1, wins2) = (0, wins2 + 1);
                    if left2 == 1 {
                        break 'merge;
                    }
                }
            }
            loop {
                let in_one = |i| self.places.at(start1 + i);
                let kept = self.gallop(&two[left2 - 1], in_one, left1, left1 - 1, true);
                let count1 = left1 - kept;
                self.copy(start1 + kept, start1 + kept + left2, count1);
                left1 = kept;
                if left1 == 0 {
                    break 'merge;
                }
                take2(left1, &mut left2);
                if left2 == 1 {
                    break 'merge;
                }
                let last1 = self.places.at(start1 + left1 - 1);
                let kept = self.gallop(&last1, |i| two[i].clone(), left2, left2 - 1, false);
                let count2 = left2 - kept;
                self.copy_in(&two[kept..left2], start1 + left1 + kept);
                left2 = kept;
                if count2 > 0 && left2 <= 1 {
                    break 'merge;
                }
                take1(&mut left1, left2);
                if left1 == 0 {
                    break 'merge;
                }
                min_gallop -= 1;
                if (count1.max(count2) as i32) < MIN_GALLOP {
                    break;
                }
            }
            min_gallop = min_gallop.max(0) + 2;
        }
        if !merged_all {
            self.min_gallop = min_gallop.max(1);
        }
        if left2 == 1 && left1 > 0 {
            // The first of the second run is the least of all.
            self.copy(start1, start1 + 1, left1);
            self.places.put(start1, two[0].clone());
        } else if left2 == 0 {
            broken_rules();
        } else {
            self.copy_in(&two[..left2], start1 + left1);
        }
    }
}

fn broken_rules() -> ! {
    throw(illegal_argument(
        "Comparison method violates its general contract!",
    ))
}
