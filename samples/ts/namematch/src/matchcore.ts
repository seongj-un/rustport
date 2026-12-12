// The computing core of namematch: typo-tolerant matching of query names
// against a catalog. No I/O, no module state: a partial conversion moves
// it to Rust (docs/partial.md).

/** One catalog name matched against a query. */
export interface Match {
  name: string;
  score: number;
  distance: number;
}

/** What a batch of queries found. */
export interface Summary {
  queries: number;
  matched: number;
  best: Match | null;
  note?: string;
}

/** ASCII letters to lower case, other characters as they are. */
export function fold(text: string): string {
  let out = "";
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    out += c >= 65 && c <= 90 ? String.fromCharCode(c + 32) : text[i];
  }
  return out;
}

/** Levenshtein distance over UTF-16 code units. */
export function distance(a: string, b: string): number {
  if (a === b) return 0;
  if (a.length === 0) return b.length;
  if (b.length === 0) return a.length;
  let prev: number[] = [];
  for (let j = 0; j <= b.length; j++) prev.push(j);
  for (let i = 1; i <= a.length; i++) {
    const cur: number[] = [i];
    const ca = a.charCodeAt(i - 1);
    for (let j = 1; j <= b.length; j++) {
      const cost = ca === b.charCodeAt(j - 1) ? 0 : 1;
      cur.push(Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + cost));
    }
    prev = cur;
  }
  return prev[b.length];
}

/** 1 for equal names, 0 for nothing in common; NaN for two empty names. */
export function similarity(a: string, b: string): number {
  const x = fold(a);
  const y = fold(b);
  const longest = Math.max(x.length, y.length);
  return 1 - distance(x, y) / longest;
}

/** The `limit` best catalog names for `query`, best first (ties by name). */
export function rank(catalog: string[], query: string, limit: number): Match[] {
  if (!Number.isInteger(limit) || limit < 1) {
    throw new RangeError(`limit must be a positive integer, got ${limit}`);
  }
  const found: Match[] = [];
  for (const name of catalog) {
    if (name.length === 0) continue;
    const score = similarity(name, query);
    if (score > 0) {
      found.push({ name, score, distance: distance(fold(name), fold(query)) });
    }
  }
  found.sort((p, q) => (q.score - p.score) || (p.name < q.name ? -1 : p.name > q.name ? 1 : 0));
  return found.slice(0, limit);
}

/** Every query's matches, in query order (a repeated query once). */
export function matchAll(catalog: string[], queries: string[], limit: number): Map<string, Match[]> {
  const out = new Map<string, Match[]>();
  for (const query of queries) {
    if (!out.has(query)) out.set(query, rank(catalog, query, limit));
  }
  return out;
}

/** How many queries found something, and the best match of all. */
export function summarize(results: Map<string, Match[]>, threshold: number): Summary {
  let matched = 0;
  let best: Match | null = null;
  for (const [, matches] of results) {
    if (matches.length > 0 && matches[0].score >= threshold) matched += 1;
    for (const m of matches) {
      if (best === null || m.score > best.score) best = m;
    }
  }
  const summary: Summary = { queries: results.size, matched, best };
  if (matched === 0) summary.note = "no query reached the threshold";
  return summary;
}
