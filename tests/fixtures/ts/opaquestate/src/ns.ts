// Uses through a namespace import (issue #99, Argus's opq and opq2 probes
// on PR #100): `o.name` and `o["name"]` are uses of the export; handing the
// namespace on or reading it with a computed key may reach every export.
import * as o from "./other.ts";
import * as self from "./ns.ts";

function makeLogger(): (s: number) => void {
  const seen: number[] = [];
  return (s: number) => {
    seen.push(s);
  };
}

export const nsLog = makeLogger();

export function wNsMethod(x: number): number {
  o.otherStore.bump();
  return x;
}

export function wNsHanded(x: number): number {
  [x].forEach(o.otherLog);
  return x;
}

export function wNsElement(x: number): number {
  o["otherStore"].bump();
  return x;
}

export function wNsComputed(k: string): unknown {
  return (o as Record<string, unknown>)[k];
}

export function wNsWhole(f: (m: unknown) => void): void {
  f(o);
}

export function wSelf(x: number): number {
  self.nsLog(x);
  return x;
}

export function cNsCall(x: number): number {
  o.bumpAll();
  return x;
}

export function rNsTable(x: number): number {
  return x < o.LIMITS.low ? o.LIMITS.low : x;
}

export function rNsPure(x: number): number {
  return o.twice(x);
}
