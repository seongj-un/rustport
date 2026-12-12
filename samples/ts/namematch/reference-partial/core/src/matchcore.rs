//! Converted from `matchcore.ts` by rustport.

use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};

use crate::js;
use crate::thrown::Exception;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Match {
    pub name: String,
    pub score: f64,
    pub distance: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Summary {
    pub queries: f64,
    pub matched: f64,
    pub best: Option<Match>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The reference core of the namematch sample, written by a person: the
/// bodies the model fills in 5B, here so that `compare --partial` checks
/// the linking, the boundary and the timing on a correct core.
/// Lengths, indexes and the order of names are over UTF-16 code units, as
/// in JavaScript.
pub fn fold(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect()
}

pub fn distance(a: &str, b: &str) -> f64 {
    if a == b {
        return 0.0;
    }
    let a: Vec<u16> = a.encode_utf16().collect();
    let b: Vec<u16> = b.encode_utf16().collect();
    if a.is_empty() {
        return b.len() as f64;
    }
    if b.is_empty() {
        return a.len() as f64;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur: Vec<usize> = vec![0; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for j in 1..=b.len() {
            let cost = usize::from(ca != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()] as f64
}

pub fn similarity(a: &str, b: &str) -> f64 {
    let x = fold(a);
    let y = fold(b);
    let longest = x.encode_utf16().count().max(y.encode_utf16().count()) as f64;
    1.0 - distance(&x, &y) / longest
}

pub fn rank(catalog: &[String], query: &str, limit: f64) -> Result<Vec<Match>, Exception> {
    let integer = limit.is_finite() && limit.trunc() == limit;
    if !integer || limit < 1.0 {
        return Err(js::JsError::new(
            "RangeError",
            &format!(
                "limit must be a positive integer, got {}",
                js::number_to_string(limit)
            ),
        )
        .into());
    }
    let folded_query = fold(query);
    let mut found: Vec<Match> = Vec::new();
    for name in catalog {
        if name.is_empty() {
            continue;
        }
        let score = similarity(name, query);
        if score > 0.0 {
            found.push(Match {
                name: name.clone(),
                score,
                distance: distance(&fold(name), &folded_query),
            });
        }
    }
    found.sort_by(|p, q| {
        q.score
            .partial_cmp(&p.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| p.name.encode_utf16().cmp(q.name.encode_utf16()))
    });
    found.truncate(limit as usize);
    Ok(found)
}

pub fn match_all(
    catalog: &[String],
    queries: &[String],
    limit: f64,
) -> Result<IndexMap<String, Vec<Match>>, Exception> {
    let mut out: IndexMap<String, Vec<Match>> = IndexMap::new();
    for query in queries {
        if !out.contains_key(query) {
            let matches = rank(catalog, query, limit)?;
            out.insert(query.clone(), matches);
        }
    }
    Ok(out)
}

pub fn summarize(results: &IndexMap<String, Vec<Match>>, threshold: f64) -> Summary {
    let mut matched = 0.0;
    let mut best: Option<&Match> = None;
    for matches in results.values() {
        if !matches.is_empty() && matches[0].score >= threshold {
            matched += 1.0;
        }
        for m in matches {
            if best.is_none_or(|b| m.score > b.score) {
                best = Some(m);
            }
        }
    }
    Summary {
        queries: results.len() as f64,
        matched,
        best: best.cloned(),
        note: (matched == 0.0).then(|| "no query reached the threshold".to_string()),
    }
}
