// A `let` one module changes and another reads.
export let total = 0;

export function count(by: number): number {
  total += by;
  return total;
}
