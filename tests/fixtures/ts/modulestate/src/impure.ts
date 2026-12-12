// State, output and randomness behind module-level names (issue #94, the
// eight shapes of Momus's review of PR #93), and pure functions beside
// them that must stay candidates.

function makeLogger(): (s: string) => void {
  return (s: string) => {
    process.stderr.write(s + "\n");
  };
}

function makeCounter(): () => number {
  let n = 0;
  return () => {
    n += 1;
    return n;
  };
}

function createStore(): { items: number[] } {
  return { items: [] };
}

function build(): number[] {
  return [1, 2, 3];
}

interface Command {
  name: string;
  run: () => number;
}

const out = console;
const log = makeLogger();
const nextId = makeCounter();
const store = createStore();
const seen: Record<string, number> = Object.create(null);
const HAS_A = /a/g;
const { random } = Math;
const WORD = /^[a-z]+$/;
const LIMIT = 10;
const NAME = "x";
const TABLE = build();
const NOW = Date.now();
const SQUARES = [1, 4, 9];
const COMMANDS: Command[] = [{ name: "a", run: () => 1 }];
const byName = new Map<string, Command>(COMMANDS.map((c) => [c.name, c]));

// 1. An alias of `console`.
export function chatty(x: number): number {
  out.log("chatty", x);
  return x;
}

// 2. A logger a call made.
export function logged(x: number): number {
  log("logged");
  return x + 1;
}

// 3. A closure counter.
export function tick(): number {
  return nextId();
}

// 4. A store a call made.
export function remember(x: number): number {
  store.items.push(x);
  return store.items.length;
}

// 5. `Object.create(null)` written to.
export function countSeen(k: string): number {
  seen[k] = (seen[k] ?? 0) + 1;
  return seen[k];
}

// 6. A `g` regular expression: `lastIndex` stays between calls.
export function hasA(s: string): boolean {
  return HAS_A.test(s);
}

// 7. `const { random } = Math`.
export function rolled(): number {
  return random();
}

// 8. `const m = Math` in the function.
export function rolledLocal(): number {
  const m = Math;
  return m.random();
}

// The time at import, read later.
export function stamped(x: number): number {
  return x + NOW;
}

// A function stored in a table, called.
export function runFirst(): number {
  return COMMANDS[0].run();
}

// Pure: a regular expression without `g`, constant primitives, read-only
// tables (one a call made), `Math.max` through an alias, a Map lookup.
export function isWord(s: string): boolean {
  return WORD.test(s);
}

export function capped(x: number): number {
  return Math.min(x, LIMIT) + NAME.length;
}

export function lookup(i: number): number {
  return TABLE[i] + SQUARES[i];
}

export function biggest(xs: number[]): number {
  const m = Math;
  return m.max(...xs);
}

export function findCommand(name: string): string {
  return byName.get(name)?.name ?? "";
}
