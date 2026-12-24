// The bodies of dupfind's core for the selection `near_pairs`,
// `edit_distance`, `group_pairs` (the bundle adds `normalize`), written by
// hand from `samples/python/dupfind/src/textcore.py` alone: what a model's
// answer to the fill request holds. `tests/partial_fill.rs` sends it as
// that answer; it is no recording of a model. The module's cache
// `_NORMALIZED` has no function here: only `cached_normalize` reads it, and
// that one stays in Python, so a fill does not ask for it.

pub fn normalize(name: &str) -> String {
    let lowered = name.to_lowercase();
    let words = py::split(&lowered, None, -1).unwrap_or_default();
    words.join(" ")
}

pub fn edit_distance(a: &str, b: &str) -> i64 {
    let mut longer: Vec<char> = a.chars().collect();
    let mut shorter: Vec<char> = b.chars().collect();
    if longer.len() < shorter.len() {
        std::mem::swap(&mut longer, &mut shorter);
    }
    let mut previous: Vec<i64> = (0..=shorter.len() as i64).collect();
    for (i, ca) in longer.iter().enumerate() {
        let mut current: Vec<i64> = Vec::with_capacity(shorter.len() + 1);
        current.push(i as i64 + 1);
        for (j, cb) in shorter.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            let best = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
            current.push(best);
        }
        previous = current;
    }
    previous[previous.len() - 1]
}

pub fn near_pairs(names: &[String], max_distance: i64) -> Result<Vec<(i64, i64, i64)>, Exception> {
    if max_distance < 0 {
        return Err(py::PyErr::value_error(format!(
            "max distance must be 0 or more, not {max_distance}"
        ))
        .into());
    }
    let keys: Vec<String> = names.iter().map(|name| normalize(name)).collect();
    let lengths: Vec<i64> = keys.iter().map(|key| py::len(key) as i64).collect();
    let mut pairs = Vec::new();
    for i in 0..keys.len() {
        for j in (i + 1)..keys.len() {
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

// A Python list index: a negative one counts from the end, and one
// outside the list is an IndexError, which this function cannot return.
fn list_slot(len: usize, index: i64) -> usize {
    let n = len as i64;
    let at = if index < 0 { index + n } else { index };
    if at < 0 || at >= n {
        panic!("list index out of range");
    }
    at as usize
}

fn find_root(parent: &mut [i64], start: i64) -> i64 {
    let mut x = start;
    loop {
        let at = list_slot(parent.len(), x);
        if parent[at] == x {
            return x;
        }
        let up = parent[list_slot(parent.len(), parent[at])];
        parent[at] = up;
        x = up;
    }
}

pub fn group_pairs(count: i64, pairs: &[(i64, i64, i64)]) -> Vec<Vec<i64>> {
    let mut parent: Vec<i64> = (0..count).collect();
    for &(i, j, _) in pairs {
        let a = find_root(&mut parent, i);
        let b = find_root(&mut parent, j);
        if a != b {
            let at = list_slot(parent.len(), a.max(b));
            parent[at] = a.min(b);
        }
    }
    let mut groups: std::collections::BTreeMap<i64, Vec<i64>> = std::collections::BTreeMap::new();
    for i in 0..count {
        let root = find_root(&mut parent, i);
        groups.entry(root).or_default().push(i);
    }
    groups
        .into_values()
        .filter(|members| members.len() > 1)
        .collect()
}
