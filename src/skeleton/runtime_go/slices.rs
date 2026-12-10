//! Go's `slices`: `Sort`, `SortFunc`, `SortStableFunc`, `Contains`,
//! `ContainsFunc`, `Index`, `IndexFunc`, `Equal`, `Reverse`, `Max`, `Min`,
//! `BinarySearch`, and `Sorted` and `Collect` over what `go::maps::keys`
//! and `go::maps::values` give (Go's iterators are `Vec`s here).
//! `SortFunc` is not stable in Go: output that depends on the order of
//! elements it calls equal is outside stage 4.

use std::cmp::Ordering;

use super::cmp::Ordered;

/// `slices.Sort(x)`: in `cmp.Compare` order (NaN first).
pub fn sort<T: Ordered>(x: &mut [T]) {
    x.sort_by(|a, b| a.go_cmp(b));
}

/// `slices.SortFunc(x, cmp)`: `cmp` gives a negative number, zero or a
/// positive number.
pub fn sort_func<T>(x: &mut [T], mut cmp: impl FnMut(&T, &T) -> i64) {
    x.sort_by(|a, b| cmp(a, b).cmp(&0));
}

/// `slices.SortStableFunc(x, cmp)`.
pub fn sort_stable_func<T>(x: &mut [T], mut cmp: impl FnMut(&T, &T) -> i64) {
    x.sort_by(|a, b| cmp(a, b).cmp(&0));
}

/// `slices.Sorted(seq)`: the values, sorted.
pub fn sorted<T: Ordered>(mut values: Vec<T>) -> Vec<T> {
    sort(&mut values);
    values
}

/// `slices.Collect(seq)`.
pub fn collect<T>(values: Vec<T>) -> Vec<T> {
    values
}

/// `slices.Contains(s, v)`.
pub fn contains<T: PartialEq>(s: &[T], v: &T) -> bool {
    s.contains(v)
}

/// `slices.ContainsFunc(s, f)`.
pub fn contains_func<T>(s: &[T], f: impl FnMut(&T) -> bool) -> bool {
    s.iter().any(f)
}

/// `slices.Index(s, v)`: -1 when absent.
pub fn index<T: PartialEq>(s: &[T], v: &T) -> i64 {
    s.iter().position(|x| x == v).map_or(-1, |i| i as i64)
}

/// `slices.IndexFunc(s, f)`.
pub fn index_func<T>(s: &[T], f: impl FnMut(&T) -> bool) -> i64 {
    s.iter().position(f).map_or(-1, |i| i as i64)
}

/// `slices.Equal(a, b)`: same length and elements (`NaN != NaN`).
pub fn equal<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    a == b
}

/// `slices.Reverse(s)`.
pub fn reverse<T>(s: &mut [T]) {
    s.reverse();
}

/// `slices.Max(x)`: panics on an empty slice as Go does; NaN wins.
pub fn max<T: Ordered>(x: &[T]) -> T {
    let Some(first) = x.first() else {
        panic!("slices.Max: empty list");
    };
    x[1..].iter().fold(first.clone(), |m, v| m.go_max(v))
}

/// `slices.Min(x)`.
pub fn min<T: Ordered>(x: &[T]) -> T {
    let Some(first) = x.first() else {
        panic!("slices.Min: empty list");
    };
    x[1..].iter().fold(first.clone(), |m, v| m.go_min(v))
}

/// `slices.BinarySearch(x, target)`: where `target` is or would go in
/// sorted `x`, and whether it is there.
pub fn binary_search<T: Ordered>(x: &[T], target: &T) -> (i64, bool) {
    let n = x.len();
    let (mut i, mut j) = (0usize, n);
    while i < j {
        let h = (i + j) >> 1;
        if x[h].go_cmp(target) == Ordering::Less {
            i = h + 1;
        } else {
            j = h;
        }
    }
    let found = i < n && x[i].go_cmp(target) == Ordering::Equal;
    (i as i64, found)
}
