// Calls the boundary functions with edge values and prints what came back.
import { check, grow, keyed, mark, reorder, same, shift, sums, total } from "./edge.ts";
import type { Point } from "./edge.ts";

function num(x: number): string {
  return Object.is(x, -0) ? "-0" : String(x);
}

function point(p: Point): string {
  const y = "y" in p ? ` y=${num(p.y as number)}` : " (no y)";
  return `{x=${num(p.x)}${y} label=${p.label} keys=${Object.keys(p).join(",")}}`;
}

function map(m: Map<string, number>): string {
  const parts: string[] = [];
  for (const [k, v] of m) parts.push(`${k}=${num(v)}`);
  return `Map(${parts.join(" ")})`;
}

function keys(m: Map<number, string>): string {
  const parts: string[] = [];
  for (const [k, v] of m) parts.push(`${num(k)}=${v}`);
  return `Map(${parts.join(" ")})`;
}

function attempt(f: () => string): string {
  try {
    return f();
  } catch (e) {
    const err = e as Error;
    return `${err.name}: ${err.message}`;
  }
}

class Shape {
  x = 1;
  label = "class";
}

const mode = process.argv[2] ?? "plain";
if (mode === "tamper") {
  // Globals the linking code would use, replaced after it loaded.
  Map.prototype.forEach = function () {
    throw new Error("tampered forEach");
  };
  Object.getOwnPropertyDescriptor = () => undefined;
  Array.isArray = ((_: unknown) => false) as typeof Array.isArray;
  JSON.stringify = () => "tampered";
  Object.freeze = <T>(o: T): T => o;
  Reflect.apply = () => {
    throw new Error("tampered apply");
  };
}
if (mode === "many") {
  const xs: number[] = [];
  for (let i = 0; i < 2000; i++) xs.push(i);
  let t = 0;
  for (let i = 0; i < 2000; i++) t += total(xs);
  console.log(`many ${t}`);
} else if (mode === "order") {
  console.log(`reorder ${point(reorder({ x: 1, label: "r" }))}`);
} else {
  for (const x of [1.5, -0, 0, NaN, Infinity, -Infinity, 2 ** 53 + 2, 2 ** 60, -(2 ** 70), 5e-324]) {
    console.log(`same ${num(same(x))}`);
  }
  for (const s of ["abc", "", "한글", "😀", "a\uD800b", "\uDC00"]) {
    console.log(`mark ${mark(s)}`);
  }
  console.log(`shift ${point(shift({ x: 1, label: "a" }, null))}`);
  console.log(`shift ${point(shift({ x: 1, y: -0, label: "b" }, 0.5))}`);
  console.log(`shift ${point(shift({ x: 2, label: "c", z: 3 } as Point, 1))}`);
  console.log(`shift ${point(shift(new Shape() as unknown as Point, 1))}`);
  console.log(`shift ${point(shift(Object.assign(Object.create(null), { x: 3, label: "d" }) as Point, 2))}`);
  // A proxy, a getter and a symbol property do not cross (the original
  // reads them as it always does). The getter is on the optional `y`: read
  // as a value it would be absent.
  console.log(`shift ${point(shift(new Proxy({ x: 4, label: "p" }, {}) as Point, 1))}`);
  const getter = { x: 5, label: "g" } as Point;
  Object.defineProperty(getter, "y", { get: () => 7, enumerable: true });
  console.log(`shift ${point(shift(getter, 1))}`);
  console.log(`shift ${point(shift({ x: 6, label: "s", [Symbol("k")]: 1 } as Point, 1))}`);
  console.log(`sums ${map(sums(new Map([["a", [1, 2.5]], ["b", []], ["c", [-0]]])))}`);
  console.log(`sums ${map(sums(new Map([[1, [2]]]) as unknown as Map<string, number[]>))}`);
  const holes: number[] = [1, 2, 3];
  delete holes[1];
  console.log(`sums ${attempt(() => map(sums(new Map([["h", holes]]))))}`);
  console.log(`check ${attempt(() => String(check("")))}`);
  console.log(`check ${attempt(() => String(check("abcd")))}`);
  // -0 and 0 are one key, so are the two NaNs; 2^53 and 2^53 + 2 are two.
  const numbers = new Map<number, string>([
    [3, "c"],
    [-0, "z"],
    [NaN, "n"],
    [2 ** 53 + 2, "p"],
    [2 ** 53, "q"],
    [-(2 ** 70), "r"],
    [1e300, "h"],
    [5e-324, "s"],
    [0, "zero"],
    [NaN, "n2"],
  ]);
  console.log(`keyed ${keys(keyed(numbers))}`);
  console.log(`keyed ${keys(keyed(new Map<number, string>()))}`);
  // A string key does not cross: the call goes back to the original.
  console.log(`keyed ${keys(keyed(new Map([["s", "x"]]) as unknown as Map<number, string>))}`);
  console.log(`grow ${grow([1, 2])}`);
  if (mode === "abort") {
    // Ends without the exit event: no record is written.
    process.abort();
  }
}
