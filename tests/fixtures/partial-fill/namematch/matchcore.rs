// The bodies of namematch's core for the selection `matchAll`, `rank`,
// `distance` (the bundle adds `fold`, `similarity`), written by hand from
// `samples/ts/namematch/src/matchcore.ts` alone: what a model's answer to
// the fill request holds. `tests/partial_fill.rs` sends it as that answer;
// it is no recording of a model.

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
    let x: Vec<u16> = a.encode_utf16().collect();
    let y: Vec<u16> = b.encode_utf16().collect();
    if x.is_empty() {
        return y.len() as f64;
    }
    if y.is_empty() {
        return x.len() as f64;
    }
    let mut prev: Vec<usize> = (0..=y.len()).collect();
    for (i, ca) in x.iter().enumerate() {
        let mut cur: Vec<usize> = Vec::with_capacity(y.len() + 1);
        cur.push(i + 1);
        for (j, cb) in y.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            let best = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
            cur.push(best);
        }
        prev = cur;
    }
    prev[y.len()] as f64
}

pub fn similarity(a: &str, b: &str) -> f64 {
    let x = fold(a);
    let y = fold(b);
    let longest = js::len(&x).max(js::len(&y));
    1.0 - distance(&x, &y) / longest as f64
}

pub fn rank(catalog: &[String], query: &str, limit: f64) -> Result<Vec<Match>, Exception> {
    let whole = limit.is_finite() && limit.fract() == 0.0;
    if !whole || limit < 1.0 {
        let message = format!(
            "limit must be a positive integer, got {}",
            js::number_to_string(limit)
        );
        return Err(js::JsError::new("RangeError", &message).into());
    }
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
                distance: distance(&fold(name), &fold(query)),
            });
        }
    }
    found.sort_by(|p, q| {
        let by_score = q.score - p.score;
        if by_score != 0.0 && !by_score.is_nan() {
            js::ordering(by_score)
        } else {
            js::compare_strings(&p.name, &q.name)
        }
    });
    if limit < found.len() as f64 {
        found.truncate(limit as usize);
    }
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
