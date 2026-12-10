//! Go's `sort`. `sort.Slice` takes the elements, not their indexes:
//! `sort.Slice(items, func(i, j int) bool { return items[i].Qty <
//! items[j].Qty })` is `go::sort::slice(&mut items, |a, b| a.qty < b.qty)`.
//! Go's `Slice`, `Sort`, `Ints`, `Strings` and `Float64s` are not stable:
//! when the order says two elements are equal, Go may leave them either
//! way, and output that depends on it is outside stage 4.

use std::cmp::Ordering;

use super::cmp::Ordered;

fn by_less<T>(less: &mut impl FnMut(&T, &T) -> bool, a: &T, b: &T) -> Ordering {
    if less(a, b) {
        Ordering::Less
    } else if less(b, a) {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// `sort.Strings(x)`: bytewise.
pub fn strings(x: &mut [String]) {
    x.sort();
}

/// `sort.Ints(x)`.
pub fn ints(x: &mut [i64]) {
    x.sort();
}

/// `sort.Float64s(x)`: NaN first.
pub fn float64s(x: &mut [f64]) {
    x.sort_by(|a, b| a.go_cmp(b));
}

/// `sort.Slice(x, less)`.
pub fn slice<T>(x: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    x.sort_by(|a, b| by_less(&mut less, a, b));
}

/// `sort.SliceStable(x, less)`: equal elements keep their order.
pub fn slice_stable<T>(x: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    x.sort_by(|a, b| by_less(&mut less, a, b));
}

/// `sort.SliceIsSorted(x, less)`.
pub fn slice_is_sorted<T>(x: &[T], mut less: impl FnMut(&T, &T) -> bool) -> bool {
    (1..x.len()).rev().all(|i| !less(&x[i], &x[i - 1]))
}

/// `sort.IntsAreSorted(x)`.
pub fn ints_are_sorted(x: &[i64]) -> bool {
    x.windows(2).all(|w| w[0] <= w[1])
}

/// `sort.StringsAreSorted(x)`.
pub fn strings_are_sorted(x: &[String]) -> bool {
    x.windows(2).all(|w| w[0] <= w[1])
}

/// `sort.Search(n, f)`: the smallest index in [0, n) for which `f` is
/// true, `n` when there is none (`f` false then true over the range).
pub fn search(n: i64, mut f: impl FnMut(i64) -> bool) -> i64 {
    let (mut i, mut j) = (0i64, n);
    while i < j {
        let h = ((i as u64 + j as u64) >> 1) as i64;
        if !f(h) {
            i = h + 1;
        } else {
            j = h;
        }
    }
    i
}

/// `sort.SearchInts(a, x)`: where `x` is or would go in sorted `a`.
pub fn search_ints(a: &[i64], x: i64) -> i64 {
    search(a.len() as i64, |i| a[i as usize] >= x)
}

/// `sort.SearchStrings(a, x)`.
pub fn search_strings(a: &[String], x: &str) -> i64 {
    search(a.len() as i64, |i| a[i as usize].as_str() >= x)
}

/// `sort.Interface`: a collection sorted by index.
pub trait Interface {
    fn len(&self) -> i64;
    fn less(&self, i: i64, j: i64) -> bool;
    fn swap(&mut self, i: i64, j: i64);
}

fn sift_down(data: &mut dyn Interface, lo: i64, hi: i64, first: i64) {
    let mut root = lo;
    loop {
        let mut child = 2 * root + 1;
        if child >= hi {
            return;
        }
        if child + 1 < hi && data.less(first + child, first + child + 1) {
            child += 1;
        }
        if !data.less(first + root, first + child) {
            return;
        }
        data.swap(first + root, first + child);
        root = child;
    }
}

/// `sort.Sort(data)`: by `Less` and `Swap` (a heap sort; not stable,
/// like Go's).
pub fn sort(data: &mut dyn Interface) {
    let n = data.len();
    for i in (0..n / 2).rev() {
        sift_down(data, i, n, 0);
    }
    for i in (1..n).rev() {
        data.swap(0, i);
        sift_down(data, 0, i, 0);
    }
}

/// `sort.IsSorted(data)`.
pub fn is_sorted(data: &dyn Interface) -> bool {
    (1..data.len()).rev().all(|i| !data.less(i, i - 1))
}
