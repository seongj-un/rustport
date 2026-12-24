// Elements that change places, and a value computed by a function the code
// is given: once, though it is read twice.
export const deck: number[] = [1, 2, 3];

const handlers: Record<string, () => number> = {
  list: () => {
    console.log("list");
    return 2;
  },
};

function dispatch(table: Record<string, () => number>, name: string): number {
  const handler = table[name];
  return handler === undefined ? 1 : handler();
}

export const code = dispatch(handlers, "list");

function swap(xs: number[], i: number, j: number): void {
  [xs[i], xs[j]] = [xs[j], xs[i]];
}

export function cut(): void {
  swap(deck, 0, 2);
}
