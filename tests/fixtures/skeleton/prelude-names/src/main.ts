// Type names that are also Rust prelude names or names every module
// imports: the skeleton must not let them hide Rust's own.

import process from "node:process";
import { process as tidy, processAll } from "./lines.ts";

type Result = { kind: "ok"; value: number } | { kind: "err"; message: string };

interface Option {
  name: string;
  on: boolean;
}

interface Rc {
  count: number;
}

class IndexMap {
  size = 0;
}

export function parse(text: string): Result {
  const n = Number(text);
  return Number.isNaN(n) ? { kind: "err", message: `bad: ${text}` } : { kind: "ok", value: n };
}

function check(text: string): number {
  if (text === "") throw new Error("empty");
  return text.length;
}

function show(option: Option, rc: Rc, map: IndexMap): string {
  return `${option.name}=${option.on} ${rc.count} ${map.size}`;
}

const r = parse(process.argv[2] ?? "");
console.log(r.kind === "ok" ? r.value : r.message, check("x"));
console.log(show({ name: "a", on: true }, { count: 1 }, new IndexMap()));
console.log(tidy(" x "), processAll([" y "]).join(","));
