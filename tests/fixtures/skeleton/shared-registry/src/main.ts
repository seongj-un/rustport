// Module constants that functions change in ways a fixed list of method
// names does not show: a project method that changes `this`
// (`registry.track`, from two functions), a change one level inside
// (`state.items.push`, `rooms[i].booked = true`), and a function that
// changes its parameter (`addTo(seen, word)`). `limits` is only read.
//
// Changes through another name: a `for ... of` variable (`floors`), the
// parameter of a `forEach` callback (`desks`, also after `filter` on
// `halls`), a local set from `find` (`tables`), an import alias and a
// namespace import (`notes`, `tally` in data.ts), a parameter passed on to
// a function that changes it (`tags` through `tagAll`) and `Object.assign`
// on a parameter (`config`). `marks` has no Rust type (a set of numbers)
// and is changed too. `labels`, `levels` and `limits` are only read, also
// through other names; `shadow` has a local of its own called `seen`;
// `order` is copied and the copies are sorted. `Registry.reset` passes
// `this.names` to a function that changes it, so it changes `this`.

import process from "node:process";
import * as data from "./data.ts";
import { config, labels, levels, notes as log } from "./data.ts";

class Registry {
  names: string[] = [];

  track(name: string): void {
    this.names.push(name);
  }

  count(): number {
    return this.names.length;
  }

  reset(): void {
    clearAll(this.names);
  }
}

function clearAll(xs: string[]): void {
  xs.length = 0;
}

interface State {
  items: string[];
}

interface Room {
  name: string;
  booked: boolean;
}

const registry = new Registry();
const state: State = { items: [] };
const rooms: Room[] = [
  { name: "a", booked: false },
  { name: "b", booked: false },
];
const seen = new Set<string>();
const limits = { max: 3 };

function addTo(set: Set<string>, word: string): void {
  set.add(word);
}

function remember(word: string): void {
  registry.track(word);
  state.items.push(word);
  addTo(seen, word);
}

function adopt(word: string): void {
  registry.track(word.toUpperCase());
}

function book(i: number): void {
  rooms[i].booked = true;
}

function report(): string {
  return `${registry.count()} ${state.items.length} ${seen.size} ${limits.max}`;
}

const floors: Room[] = [{ name: "f1", booked: false }];
const desks: Room[] = [{ name: "d1", booked: false }];
const halls: Room[] = [{ name: "h1", booked: false }];
const tables: Room[] = [{ name: "t1", booked: false }];
const tags = new Set<string>();
const marks = new Set<number>();

function closeFloors(): void {
  for (const f of floors) f.booked = true;
}

function bookDesks(): void {
  desks.forEach((d) => {
    d.booked = true;
  });
  halls.filter((h) => h.name !== "").forEach((h) => {
    h.booked = true;
  });
}

function bookTable(name: string): void {
  const t = tables.find((x) => x.name === name);
  if (t) t.booked = true;
}

function tagOne(into: Set<string>, tag: string): void {
  into.add(tag);
}

function tagAll(into: Set<string>, all: string[]): void {
  for (const t of all) tagOne(into, t);
}

function merge(target: { mode: string; strict: boolean }, extra: { strict: boolean }): void {
  Object.assign(target, extra);
}

function remark(word: string): void {
  log.push(word);
  data.tally.count += 1;
  marks.add(word.length);
}

function readOnly(): string {
  let out = "";
  for (const l of labels) out += l;
  const ground = levels.find((v) => v.open);
  levels.forEach((v) => {
    out += v.name;
  });
  return `${out} ${ground?.name ?? ""} ${limits.max}`;
}

function shadow(): number {
  const seen = new Set<number>();
  seen.add(1);
  return seen.size;
}

const order = ["b", "a", "c"];

function sortedOrder(): string[] {
  const copy = order.filter((o) => o !== "c");
  copy.sort();
  return [...order].sort().concat(copy);
}

for (const a of process.argv.slice(2)) {
  remember(a);
  adopt(a);
}
book(0);
closeFloors();
bookDesks();
bookTable("t1");
tagAll(tags, ["a", "b"]);
merge(config, { strict: true });
remark("hi");
console.log(report(), JSON.stringify(rooms), readOnly(), shadow(), sortedOrder().join(""));
registry.reset();
console.log(JSON.stringify([floors, desks, halls, tables]), tags.size, marks.size, config.strict, log.length, data.tally.count);
