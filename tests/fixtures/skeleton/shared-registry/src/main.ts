// Module constants that functions change in ways a fixed list of method
// names does not show: a project method that changes `this`
// (`registry.track`, from two functions), a change one level inside
// (`state.items.push`, `rooms[i].booked = true`), and a function that
// changes its parameter (`addTo(seen, word)`). `limits` is only read.

import process from "node:process";

class Registry {
  names: string[] = [];

  track(name: string): void {
    this.names.push(name);
  }

  count(): number {
    return this.names.length;
  }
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

for (const a of process.argv.slice(2)) {
  remember(a);
  adopt(a);
}
book(0);
console.log(report(), JSON.stringify(rooms));
