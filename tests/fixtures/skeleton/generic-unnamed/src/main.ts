// Unnamed types that use a type parameter of the declaration they are in:
// each is a struct or an enum with the parameters it uses.

interface Base<T> {
  v: T;
  sub: { t: Base<T> | null };
}

interface Page<T> {
  items: T[];
  meta: { first: T; total: number };
}

interface Store<T> {
  first: T;
  entries: { [key: string]: { value: T; at: number } };
}

type Step<T> = { kind: "go"; to: { at: T; far: boolean } } | { kind: "stop"; why: string };

interface Cell<T> {
  name: string;
  state: { kind: "full"; value: T; spare: number } | { kind: "half"; value: T };
}

interface Trio<K, V, W> {
  v: V;
  pair: { w: W; k: K };
}

interface Hook<T> {
  on: (event: { value: T; at: number }) => { ok: boolean };
}

interface Plain<T> {
  v: T;
  at: { line: number };
}

class Shelf<T> {
  private last: { value: T; count: number } | null = null;

  put(entry: { value: T; tag: string }): string {
    this.last = { value: entry.value, count: (this.last?.count ?? 0) + 1 };
    return `${entry.tag}#${this.last.count}`;
  }
}

function depth(base: Base<number>): number {
  return base.sub.t === null ? base.v : base.v + depth(base.sub.t);
}

function show(cell: Cell<string>): string {
  return `${cell.name}: ${cell.state.value} (${cell.state.kind})`;
}

const base: Base<number> = { v: 1, sub: { t: { v: 2, sub: { t: null } } } };
const page: Page<string> = { items: ["a", "b"], meta: { first: "a", total: 2 } };
const store: Store<number> = { first: 1, entries: { x: { value: 3, at: 0 } } };
const step: Step<number> = { kind: "go", to: { at: 4, far: false } };
const trio: Trio<string, number, boolean> = { v: 5, pair: { w: true, k: "k" } };
const hook: Hook<number> = { on: (event) => ({ ok: event.value > event.at }) };
const plain: Plain<string> = { v: "p", at: { line: 6 } };
const shelf = new Shelf<number>();
console.log(depth(base), show({ name: "c", state: { kind: "half", value: "h" } }));
console.log(JSON.stringify([base, page, store, step, trio, plain]));
console.log(hook.on({ value: 2, at: 1 }).ok, shelf.put({ value: 7, tag: "t" }), shelf.put({ value: 8, tag: "u" }));
