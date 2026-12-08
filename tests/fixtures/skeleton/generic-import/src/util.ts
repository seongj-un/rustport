// A generic function the rules cannot type (the model writes its
// signature), imported by another module, next to one they can.

export function firstOf<T>(items: T[]): T | undefined {
  return items[0];
}

export function twice(n: number): number {
  return n * 2;
}
