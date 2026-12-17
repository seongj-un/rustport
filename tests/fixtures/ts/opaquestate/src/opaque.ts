// What a function does with a module binding (issue #99, Argus's review of
// PR #98): every way a value may run code it holds or let it out is a
// write (`w*`); the two reads (a standard container method, a property
// read whose result is not called) and their followers stay reads (`r*`).

const HITS: number[] = [];

function makeLogger(): (n: number) => void {
  return (n: number) => {
    HITS.push(n);
  };
}

function makeCounter(): () => number {
  let n = 0;
  return () => {
    n += 1;
    return n;
  };
}

function createStore(): { items: number[]; bump: () => void } {
  const items: number[] = [];
  return { items, bump: () => { items.push(1); } };
}

class Counter {
  n = 0;
  get next(): number {
    this.n += 1;
    return this.n;
  }
}

interface Command {
  name: string;
  run: () => number;
}

const CFG = {
  get mode(): number {
    HITS.push(1);
    return 1;
  },
};
const C = new Counter();
const D: { v?: number } = {};
Object.defineProperty(D, "v", {
  get(): number {
    HITS.push(3);
    return 3;
  },
});
const ARR: number[] = [];
const OBJ: Record<string, number> = {};
const COIN = {
  valueOf(): number {
    HITS.push(6);
    return 6;
  },
};
const ITER = {
  *[Symbol.iterator](): Generator<number> {
    HITS.push(7);
    yield 1;
  },
};
const PROTO = { __proto__: { hidden: 1 } } as unknown as { hidden: number };
const log = makeLogger();
const nextId = makeCounter();
const store = createStore();
const handlers = { onItem: makeLogger() };
const COMMANDS: Command[] = [{ name: "a", run: () => 1 }, { name: "b", run: nextId }];
const FNS = [makeLogger(), makeLogger()];
const ROWS = [{ n: 1, tags: ["x"] }, { n: 2, tags: ["y"] }];
const BY_ROW = new Map([["a", { n: 1 }]]);

function bump(row: { n: number }): number {
  row.n += 1;
  return row.n;
}

function show(row: { n: number }): string {
  return `#${row.n}`;
}

// Writes: a getter, a class getter, a getter put on later, a standard
// function handed it, `valueOf`, an iterator, a `__proto__` member.
export function wGetter(x: number): number {
  return x + CFG.mode;
}
export function wClassGetter(x: number): number {
  return x + C.next;
}
export function wDefined(x: number): number {
  return x + (D.v ?? 0);
}
export function wPushCall(x: number): number {
  Array.prototype.push.call(ARR, x);
  return x;
}
export function wAssign(x: number): number {
  Object.assign(OBJ, { [String(x)]: x });
  return x;
}
export function wValueOf(x: number): number {
  return x + (COIN as unknown as number);
}
export function wSpread(x: number): number {
  return x + [...ITER].length;
}
export function wProto(x: number): number {
  return x + PROTO.hidden;
}

// Writes: a function a call made, let out or called by other names.
export function wForEach(x: number): number {
  [x].forEach(log);
  return x;
}
export function wLocalAlias(x: number): number {
  const f = nextId;
  return x + f();
}
export function wComma(x: number): number {
  return x + (HITS.length > 9 && x, nextId)();
}
export function wDestructure(x: number): number {
  const { bump: b } = store;
  b();
  return x;
}
export function wTaken(x: number): number {
  const h = handlers.onItem;
  h(x);
  return x;
}
export function wFound(name: string): number {
  return COMMANDS.find((c) => c.name === name)?.run() ?? 0;
}
export function wCallback(x: number): number {
  FNS.forEach((f) => f(x));
  return x;
}
export function wLoop(x: number): number {
  for (const f of FNS) f(x);
  return x;
}
export function wLetOut(): (n: number) => void {
  return FNS[0];
}
export function wReturned(): number[] {
  return ARR;
}

// Writes: a part changed through a name, a method or a function.
export function wRowLocal(x: number): number {
  const row = ROWS[0];
  row.n += x;
  return row.n;
}
export function wRowFound(x: number): number {
  ROWS.find((r) => r.n === x)!.tags.push("z");
  return x;
}
export function wRowGot(x: number): number {
  BY_ROW.get("a")!.n = x;
  return x;
}
export function wRowHanded(): number {
  return bump(ROWS[1]);
}

// Reads.
const TABLE: Record<string, number> = { a: 1, b: 2 };
const NAMES = ["ann", "bob"];
const BY_NAME = new Map<string, number>([["ann", 1]]);
const VOWELS = new Set(["a", "e"]);
const LIMITS = Object.freeze({ min: 1, max: 9 });
const NUMS = [3, 1, 2];
const WS = /\s+/g;
const ESC = String.fromCharCode(27);
const RULE = "-".repeat(4);

function square(x: number): number {
  return x * x;
}
const sq = square;

export function rTable(k: string): number {
  return TABLE[k] ?? 0;
}
export function rNames(n: number): string[] {
  return NAMES.map((s) => s.toUpperCase()).slice(0, n);
}
export function rMap(k: string): number {
  return (BY_NAME.get(k) ?? 0) + (VOWELS.has(k) ? 1 : 0);
}
export function rFrozen(x: number): number {
  return Math.min(LIMITS.max, Math.max(LIMITS.min, x));
}
export function rKeys(k: string): boolean {
  return k in TABLE || Object.keys(TABLE).includes(k);
}
export function rLoop(): number {
  let total = 0;
  for (const n of NUMS) total += n;
  return total + Math.max(...NUMS);
}
export function rRegex(s: string): string {
  return s.replace(WS, " ");
}
export function rPrimitives(s: string): string {
  return `${ESC}${RULE}${s}`;
}
export function rAlias(x: number): number {
  return sq(x);
}
export function rName(name: string): string {
  return COMMANDS.find((c) => c.name === name)?.name ?? "";
}
export function rReduce(): number[] {
  return ROWS.reduce((acc: number[], r) => {
    acc.push(r.n);
    return acc;
  }, []);
}
export function rRowRead(): number {
  const row = ROWS[0];
  return row.n + row.tags.length;
}
export function rRowShown(): string {
  return show(ROWS[0]);
}
