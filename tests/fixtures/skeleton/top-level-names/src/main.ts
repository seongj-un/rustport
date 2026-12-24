// Issue #155: `let` and destructuring at the top of a module, and first
// values that must be computed once, at their place.
import { count, total } from "./counter.ts";
import { code, cut, deck } from "./order.ts";

interface Point {
  x: number;
  y?: number;
  label: { text: string; tags: string[] };
}

let nextId = 1;
let indent = "  ";
let last: string | null = null;
let unset: string;

function make(name: string): string {
  last = name;
  return `${nextId++}:${name}`;
}

const { floor, max } = Math;

function origin(): Point {
  console.log("origin");
  return { x: 3.7, label: { text: "o", tags: ["a", "b"] } };
}

function read(what: string): string {
  console.log(`read ${what}`);
  return `${what}!`;
}

const [first = "none", second] = "alpha".split(" ");
const { x, y: height = 2, label: { text, tags: [head, , third] } } = origin();
let [low, high] = [5, 1];
const { name, ...rest } = { name: "n", size: 2, on: true };

console.log(first, second, x, height, text, head, third);
[low, high] = [high, low];

const before = make("a");
const seen = nextId;
nextId = 10;
const after = read(make("b"));
console.log(before, seen, after, nextId);

function show(): void {
  console.log(`${indent}${low} ${high} ${name} ${rest.size} ${rest.on} ${last} ${floor(x)} ${max(low, height)}`);
  console.log(unset === undefined ? "unset" : unset);
}

show();
unset = `set ${count(2)}`;
count(3);
show();
console.log(total);
cut();
console.log(deck.join(" "), code, code);
