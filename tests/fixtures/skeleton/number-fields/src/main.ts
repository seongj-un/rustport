// Class fields that start at Infinity, -Infinity and NaN.

import process from "node:process";

class Range {
  min = Infinity;
  max = -Infinity;
  last = NaN;
  count = -1;

  add(x: number): void {
    if (x < this.min) this.min = x;
    if (x > this.max) this.max = x;
    this.last = x;
    this.count += 1;
  }
}

const range = new Range();
for (const a of process.argv.slice(2)) range.add(Number(a));
console.log(range.min, range.max, range.last, range.count);
