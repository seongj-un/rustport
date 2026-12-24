// Functions as values (issue #158): kept in a table, a map, a field, a list
// and another function, or only called.

interface Store {
  items: string[];
  done: number;
}

type Command = (store: Store, args: string[]) => string;

interface Entry {
  help: string;
  run: Command;
}

const COMMANDS: Record<string, Entry> = {
  add: { help: "add an item", run: add },
  list: { help: "show the items", run: (store) => store.items.join(",") },
};

const extra = new Map<string, (store: Store, args: string[]) => string>();

function add(store: Store, args: string[]): string {
  if (args.length === 0) throw new Error("nothing to add");
  store.items.push(args[0]);
  return `added ${args[0]}`;
}

function register(name: string, run: (store: Store, args: string[]) => string): void {
  extra.set(name, run);
}

function dispatch(store: Store, line: string): string {
  const [name, ...args] = line.split(" ");
  const entry = COMMANDS[name];
  if (entry !== undefined) return entry.run(store, args);
  const run = extra.get(name);
  if (run === undefined) return `unknown: ${name}`;
  return run(store, args);
}

class Emitter {
  private handlers = new Map<string, ((value: number) => void)[]>();
  private any: ((name: string) => void) | null = null;

  on(name: string, handler: (value: number) => void): void {
    const list = this.handlers.get(name) ?? [];
    list.push(handler);
    this.handlers.set(name, list);
  }

  off(name: string, handler: (value: number) => void): void {
    const list = this.handlers.get(name) ?? [];
    this.handlers.set(name, list.filter((h) => h !== handler));
  }

  onAny(handler: (name: string) => void): void {
    this.any = handler;
  }

  emit(name: string, value: number): void {
    this.any?.(name);
    for (const handler of this.handlers.get(name) ?? []) handler(value);
  }
}

class Sorter {
  private cmp: (a: number, b: number) => number;
  private onSwap?: (a: number, b: number) => void;

  constructor(cmp: (a: number, b: number) => number, onSwap?: (a: number, b: number) => void) {
    this.cmp = cmp;
    this.onSwap = onSwap;
  }

  sort(list: number[]): number[] {
    const out = [...list];
    for (let i = 0; i < out.length; i++) {
      for (let j = i + 1; j < out.length; j++) {
        if (this.cmp(out[i], out[j]) > 0) {
          this.onSwap?.(out[i], out[j]);
          const held = out[i];
          out[i] = out[j];
          out[j] = held;
        }
      }
    }
    return out;
  }
}

function compose(f: (n: number) => number, g: (n: number) => number): (n: number) => number {
  return (n) => g(f(n));
}

// Kept because `compose` keeps what it is given.
function thrice(f: (n: number) => number): (n: number) => number {
  return compose(f, compose(f, f));
}

// Only called: borrowed.
function count(list: number[], keep: (n: number) => boolean): number {
  return list.filter(keep).length;
}

function apply(n: number, f: (n: number) => number, g?: (n: number) => number): number {
  const once = f(n);
  return g ? g(once) : once;
}

function main(): void {
  const store: Store = { items: [], done: 0 };
  register("count", (s) => String(s.items.length));
  register("finish", (s) => {
    s.done += 1;
    return `done ${s.done}`;
  });
  for (const line of ["add milk", "add eggs", "list", "count", "finish", "finish", "x"]) {
    console.log(dispatch(store, line));
  }
  try {
    dispatch(store, "add");
  } catch (e) {
    console.log((e as Error).message);
  }

  const log: string[] = [];
  const emitter = new Emitter();
  const second = (n: number): void => { log.push(`second ${n}`); };
  emitter.on("tick", (n) => { log.push(`tick ${n}`); });
  emitter.on("tick", second);
  emitter.onAny((name) => { log.push(`any ${name}`); });
  emitter.emit("tick", 1);
  emitter.off("tick", second);
  emitter.emit("tick", 2);
  console.log(log.join("; "));

  let swaps = 0;
  const sorter = new Sorter((a, b) => a - b, () => { swaps += 1; });
  console.log(sorter.sort([3, 1, 2]).join(","), swaps);
  console.log(new Sorter((a, b) => b - a).sort([3, 1, 2]).join(","));

  console.log(compose((n) => n + 1, (n) => n * 10)(4), thrice((n) => n * 2)(1));
  console.log(count([1, 2, 3], (n) => n > 1), apply(2, (n) => n * 3), apply(2, (n) => n * 3, (n) => n + 1));
}

main();
