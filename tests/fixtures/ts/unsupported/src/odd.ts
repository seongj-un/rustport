// Constructs v1 does not convert. Each must show up in `unsupported`.

import chalk from "chalk";

export enum Level {
  Low,
  High,
}

namespace Inner {
  export const x = 1;
}

export let counter = 0;

export async function fetchIt(): Promise<number> {
  return 1;
}

export class Box {
  constructor(private value: number) {}

  get size(): number {
    return this.value;
  }
}

export { counter as count };

export function plain(): string {
  return chalk;
}
