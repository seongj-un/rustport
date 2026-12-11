//! The reference core of dupfind's partial conversion, written by hand
//! (docs/partial.md): what the model fills in 5B, with the signatures the
//! rules write for `convert --partial` with `../rustport-partial.toml`.
//! Tests put this file over the skeleton's `core/src/textcore.rs` and run
//! `compare --partial`.

use crate::py;
use crate::thrown::Exception;

/// `" ".join(name.lower().split())`.
pub fn normalize(name: &str) -> String {
    let words = py::split(&name.to_lowercase(), None, -1).unwrap_or_default();
    words.join(" ")
}

/// Levenshtein distance by code points.
pub fn edit_distance(a: &str, b: &str) -> i64 {
    let (mut a, mut b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len() < b.len() {
        std::mem::swap(&mut a, &mut b);
    }
    let mut previous: Vec<i64> = (0..=b.len() as i64).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut current = Vec::with_capacity(b.len() + 1);
        current.push(i as i64 + 1);
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            let best = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
            current.push(best);
        }
        previous = current;
    }
    previous[b.len()]
}

pub fn near_pairs(names: &[String], max_distance: i64) -> Result<Vec<(i64, i64, i64)>, Exception> {
    if max_distance < 0 {
        return Err(Exception::Error(py::PyErr::value_error(format!(
            "max distance must be 0 or more, not {max_distance}"
        ))));
    }
    let keys: Vec<String> = names.iter().map(|n| normalize(n)).collect();
    let lengths: Vec<i64> = keys.iter().map(|k| k.chars().count() as i64).collect();
    let mut pairs = Vec::new();
    for i in 0..keys.len() {
        for j in i + 1..keys.len() {
            if (lengths[i] - lengths[j]).abs() > max_distance {
                continue;
            }
            let distance = edit_distance(&keys[i], &keys[j]);
            if distance <= max_distance {
                pairs.push((i as i64, j as i64, distance));
            }
        }
    }
    Ok(pairs)
}

pub fn group_pairs(count: i64, pairs: &[(i64, i64, i64)]) -> Vec<Vec<i64>> {
    let count = count.max(0) as usize;
    let mut parent: Vec<usize> = (0..count).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for &(i, j, _) in pairs {
        let (a, b) = (find(&mut parent, i as usize), find(&mut parent, j as usize));
        if a != b {
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<i64>> = std::collections::BTreeMap::new();
    for i in 0..count {
        let root = find(&mut parent, i);
        groups.entry(root).or_default().push(i as i64);
    }
    groups
        .into_values()
        .filter(|members| members.len() > 1)
        .collect()
}

/// `(h * 131 + x) % modulus`, Python's `%` for a positive modulus. The
/// product can pass i64 (the case `fingerprint-near-limit`) while the
/// value fits: Python ints do not overflow, so it is computed in i128.
/// A core that overflows there goes back to the original and the
/// function comparison counts it as a core difference.
fn step(h: i64, x: i64, modulus: i64) -> i64 {
    let value = (i128::from(h) * 131 + i128::from(x)).rem_euclid(i128::from(modulus));
    i64::try_from(value).expect("below the modulus")
}

pub fn fingerprint(names: &[String], modulus: i64) -> Result<i64, Exception> {
    if modulus <= 0 {
        return Err(Exception::Error(py::PyErr::value_error(
            "modulus must be positive",
        )));
    }
    let mut h = 7;
    for name in names {
        for ch in normalize(name).chars() {
            h = step(h, ch as i64, modulus);
        }
        h = step(h, 1, modulus);
    }
    Ok(h)
}
