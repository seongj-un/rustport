// Module data copied, handed to project functions or let out by a part
// (issue #99, Momus's leak and readonly3 probes on PR #100). Each binding
// has its own reader next to the function using it.

// A part handed to a function that returns its parameter: let out.
function pick(a: number[]): number[] {
  return a;
}
const TABLE = { rows: [1, 2, 3] };
export function wLeak(): number[] {
  return pick(TABLE.rows);
}
export function rowsLen(): number {
  return TABLE.rows.length;
}

// A part that is not a primitive, returned: let out.
const TABLE2 = { rows: [1, 2, 3] };
export function wDirect(): number[] {
  return TABLE2.rows;
}
export function rowsLen2(): number {
  return TABLE2.rows.length;
}

// The whole binding handed to a function that returns a number and changes
// nothing: a read.
function dot(a: number[], b: readonly number[]): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i] * (b[i] ?? 0);
  return s;
}
const WEIGHTS = [0.5, 0.25, 0.25];
export function rScore(x: number[]): number {
  return dot(x, WEIGHTS);
}
export function weightCount(): number {
  return WEIGHTS.length;
}

// Primitives spread into new literals, a new Set, Object.assign: reads.
const DEFAULTS = { width: 80, indent: 2 };
export function rWithWidth(w: number): number {
  const o = { ...DEFAULTS, width: w };
  return o.width + o.indent;
}
const BASE = [1, 2, 3];
export function rExtended(x: number): number[] {
  return [...BASE, x];
}
const KEYWORDS = ["if", "else", "for"];
export function rKeywordCount(words: string[]): number {
  const set = new Set(KEYWORDS);
  return words.filter((w) => set.has(w)).length;
}
const OPTS = { retries: 3 };
export function rCopiedRetries(): number {
  return Object.assign({}, OPTS).retries;
}
const LETTERS = ["b", "a", "c"];
export function rSortedLetters(): string[] {
  return [...LETTERS].sort();
}
export function isKeyword(s: string): boolean {
  return KEYWORDS.includes(s);
}

// An enum's member is a primitive: a part handed to any call is a read.
// (The rules do not convert enums, nor a type naming one: the table is
// typed by number so the skeleton of this fixture builds.)
enum Edge {
  Left,
  Right,
}
const EDGES: Record<string, number> = { l: Edge.Left, r: Edge.Right };
export function rEdge(k: string, sink: { put(e: number): void }): void {
  sink.put(EDGES[k]);
}
// So is a primitive member of a constant object (yoga's `Edge.All`).
const Side = { L: 0, R: 1 } as const;
const SIDES: Record<string, number> = { l: Side.L, r: Side.R };
export function rSide(k: string, sink: { put(e: number): void }): void {
  sink.put(SIDES[k]);
}

// Arrays spread: the copy shares them.
const NESTED = [[1], [2]];
export function wNestedCopy(): number[][] {
  return [...NESTED];
}
// So does a Set of objects spread.
const PAIRS = new Set([{ a: 1 }]);
export function wSetCopy(): { a: number }[] {
  return [...PAIRS];
}

// Handed to a pure function next to a callback it could hand it to.
function each(a: number[], f: (x: number[]) => void): number {
  f(a);
  return a.length;
}
const W2 = [1, 2];
export function wViaCallback(): number {
  return each(W2, (a) => {
    a.push(1);
  });
}

// Handed to a function whose callee changes its parameter.
function bumpFirst(a: number[]): void {
  a[0] += 1;
}
function firstBumped(a: number[]): number {
  bumpFirst(a);
  return a[0];
}
const W3 = [1, 2];
export function wThroughCallee(): number {
  return firstBumped(W3);
}

// A mutable array handed out.
const SHARED: number[] = [];
export function wShared(): number[] {
  return SHARED;
}
