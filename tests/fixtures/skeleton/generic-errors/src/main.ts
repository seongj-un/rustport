class Failure<T> extends Error {
  value: T;
  constructor(value: T) {
    super("failure");
    this.value = value;
  }
  describe(): string {
    return `${this.message}: ${String(this.value)}`;
  }
}
class Sub extends Failure<number> {}
class Plain extends Error {}
interface Report {
  last: Failure<number> | null;
  count: number;
}
type Pick1 = <T>(items: T[]) => T;
interface Ops {
  first: <T>(items: T[]) => T;
  label: string;
}

export function describe(f: Failure<string>): string {
  return f.describe();
}
export function wrap(n: number): Sub {
  return new Sub(n);
}
export function report(): Report {
  return { last: null, count: 0 };
}
function apply(pick: Pick1, items: number[]): number {
  return pick(items);
}
const firstOf: Pick1 = (items) => items[0];
const ops: Ops = { first: firstOf, label: "ops" };

function check(n: number): number {
  if (n < 0) {
    throw new Plain("negative");
  }
  return n;
}
try {
  console.log(check(1), apply(firstOf, [4, 5]), ops.label);
  check(-1);
} catch (e) {
  console.log((e as Error).message);
}
