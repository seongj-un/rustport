// Boundary values of the TypeScript partial conversion (tests/partial_ts.rs).

export interface Point {
  x: number;
  y?: number;
  label: string;
}

/** The number back as it came: -0, NaN, Infinity, integers past 2^53. */
export function same(x: number): number {
  return x;
}

/** The text with a mark; a lone surrogate cannot cross. */
export function mark(s: string): string {
  return s + "!";
}

/** The point moved by `by` (1 when null); `y` stays absent when absent. */
export function shift(p: Point, by: number | null): Point {
  const d = by === null ? 1 : by;
  if (p.y === undefined) return { x: p.x + d, label: p.label };
  return { x: p.x + d, y: p.y + d, label: p.label };
}

/** Changes its argument through an expression the static facts do not
 * follow to a parameter (what `Object.freeze` hands back): only the
 * run-time comparison of the argument sees it. */
export function grow(xs: number[]): number {
  Object.freeze({ xs }).xs.push(0);
  return xs.length;
}

/** A point built in another order than declared: the core's object has
 * the declared order, and the comparison catches the difference. */
export function reorder(p: Point): Point {
  return { label: p.label, x: p.x };
}

/** The sum of each key's numbers, in the map's order. */
export function sums(m: Map<string, number[]>): Map<string, number> {
  const out = new Map<string, number>();
  for (const [k, xs] of m) {
    let t = 0;
    for (const x of xs) t += x;
    out.set(k, t);
  }
  return out;
}

/** A RangeError for an empty name. */
export function check(name: string): boolean {
  if (name.length === 0) throw new RangeError("empty name");
  return name.length > 3;
}

/** The sum of the numbers (called many times by the `many` case). */
export function total(xs: number[]): number {
  let t = 0;
  for (const x of xs) t += x;
  return t;
}

/** Each value with its key, in the map's order, then a value set at `-0`:
 * the keys cross as `Map` compares them (SameValueZero: -0 is +0, NaN is
 * one key) and keep their bits, past 2^53 too. */
export function keyed(m: Map<number, string>): Map<number, string> {
  const out = new Map<number, string>();
  for (const [k, v] of m) out.set(k, `${v}@${k}`);
  out.set(-0, out.has(0) ? "zero again" : "zero");
  return out;
}
