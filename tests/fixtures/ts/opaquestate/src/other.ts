// Module bindings and functions `ns.ts` reaches through a namespace import
// (issue #99, Argus's opq2 probe on PR #100).
const LOG: number[] = [];

function makeLogger(): (s: number) => void {
  return (s: number) => {
    LOG.push(s);
  };
}

export const otherLog = makeLogger();
export const otherStore = (() => {
  const items: number[] = [];
  return { items, bump: () => { items.push(1); } };
})();
export const LIMITS = { low: 1, high: 9 };

export function bumpAll(): void {
  otherStore.bump();
}

export function twice(x: number): number {
  return x * 2;
}
