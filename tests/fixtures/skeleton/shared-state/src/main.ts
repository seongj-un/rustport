// A module constant that functions change, and a class with a
// TypeScript-private field (printed by JSON.stringify) and a #private one
// (left out).

import process from "node:process";

const seen = new Set<string>();
const totals: Record<string, number> = {};

class Stats {
  private count = 0;
  #secret = "x";
  label = "stats";

  bump(): void {
    this.count += 1;
    this.#secret += "x";
  }
}

function mark(word: string): boolean {
  if (seen.has(word)) return false;
  seen.add(word);
  totals[word] = (totals[word] ?? 0) + 1;
  return true;
}

const stats = new Stats();
for (const a of process.argv.slice(2)) {
  if (mark(a)) stats.bump();
}
console.log(JSON.stringify(stats), seen.size);
