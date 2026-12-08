// A class whose fields have number keys (f64 is not hashable in Rust), and
// a type that uses it: neither can be declared by the rules.

export class Checker {
  private seen = new Set<number>();
  private counts = new Map<number, string>();

  add(id: number): boolean {
    if (this.seen.has(id)) return false;
    this.seen.add(id);
    this.counts.set(id, `#${id}`);
    return true;
  }
}

export interface Holder {
  checker: Checker;
  label: string;
}
