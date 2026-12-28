import { counter, shared } from "./counter";

interface Clock {
  name: string;
  next: () => number;
}

function makeLogger(prefix: string): (text: string) => void {
  console.log(`logger ${prefix}`);
  return (text) => console.log(`${prefix}: ${text}`);
}

function memoize(fn: (n: number) => number): (n: number) => number {
  const cache = new Map<number, number>();
  return (n) => {
    const hit = cache.get(n);
    if (hit !== undefined) return hit;
    const value = fn(n);
    cache.set(n, value);
    return value;
  };
}

function clock(name: string): Clock {
  let time = 0;
  return { name, next: () => ++time };
}

function checked(limit: number): (type: string, ...sizes: number[]) => string {
  let calls = 0;
  return (type, ...sizes) => {
    calls += 1;
    if (sizes.length > limit) throw new Error(`${type}: ${sizes.length}`);
    return `${type} ${sizes.length} ${calls}`;
  };
}

/** Keeps nothing: its functions can be made at every call. */
const twice = (fn: (n: number) => number) => (n: number): number => fn(fn(n));

const say = makeLogger("log");
console.log("before");
const fib = memoize((n) => (n < 2 ? n : fib(n - 1) + fib(n - 2)));
const next = counter(1);
const ticks = clock("t");
const check = checked(2);
const addTwo = twice((n) => n + 1);

function report(): string {
  return `${next(1)} ${ticks.next()} ${shared(1)}`;
}

say("a");
console.log(fib(80), addTwo(1));
console.log(report());
console.log(report(), ticks.name);
console.log(check("one", 1));
try {
  check("three", 1, 2, 3);
} catch (e) {
  console.log((e as Error).message);
}
console.log(check("none"));
