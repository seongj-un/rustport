import { files, kinds, leaves, lines, rows, show, tally, walk } from "./tally.ts";
import type { Marks, Same, Table } from "./tally.ts";

const names: { [id: number]: string } = { 2: "two", 1: "one" };

function named(id: number, fallback: Table<string>): string {
  return names[id] ?? fallback["none"];
}

// Types of a function: the interface is written out where it is used,
// not taken for the `Row` of the other module or a missing one.
function longest(words: string[]) {
  interface Row { word: string; size: number }
  type Found = { row: Row; total: number };
  const all: Row[] = words.map((word) => ({ word, size: word.length }));
  const found: Found = { row: all.reduce((a, b) => (b.size > a.size ? b : a)), total: all.length };
  return found;
}

// `v: T` of the `Box<number>` this gives is a number.
function boxed(n: number) {
  interface Box<T> { v: T; all: T[]; name: string }
  const box: Box<number> = { v: n, all: [n], name: "box" };
  return box;
}

const marks: Marks = { 1: "one", 2: "two" };
const same: Same = (value) => value;

function counter() {
  class Counter {
    seen = 0;
    add(): number {
      this.seen += 1;
      return this.seen;
    }
  }
  return new Counter();
}

const words = "b a 10 b".split(" ");
console.log(JSON.stringify(tally(words)), JSON.stringify(lines("a b\nb")), JSON.stringify(kinds(words)));
console.log(JSON.stringify(rows(tally(words), (a, b) => (a < b ? -1 : a > b ? 1 : 0))));
console.log(named(1, {}), named(3, { none: "?" }), JSON.stringify(longest(words)), counter().add());
console.log(JSON.stringify(boxed(3)), marks[2], same("same"));
console.log(leaves({ a: {}, b: { c: {}, d: {} } }), files({ src: [{ main: [] }, { lib: [] }], docs: [] }).join(" "));
console.log(show({ url: "u" }));
console.log(walk({ path: "/", next: (ctx, next) => "a" + next(ctx, next) }));
