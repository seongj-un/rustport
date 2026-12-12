// Reading and writing files: the I/O layer, left in TypeScript.
import { readFileSync, writeFileSync } from "node:fs";

import { HttpError } from "./minihttp.ts";

/** The non-empty lines of a file (or of stdin for `-`), trimmed. */
export function readLines(path: string): string[] {
  let text: string;
  try {
    text = path === "-" ? readFileSync(0, "utf8") : readFileSync(path, "utf8");
  } catch {
    throw new HttpError(404, `cannot read ${path}`);
  }
  return text.split("\n").map((line) => line.trim()).filter((line) => line.length > 0);
}

export function save(path: string, body: string): void {
  writeFileSync(path, body + "\n");
}

/** A deterministic catalog of `n` made-up product names (a linear congruential generator). */
export function generated(n: number, seed: number): string[] {
  const parts = ["alpha", "bravo", "cobalt", "delta", "ember", "fjord", "garnet", "harbor", "indigo", "juniper",
    "kestrel", "lumen", "maple", "nimbus", "onyx", "pixel", "quartz", "raven", "sierra", "tundra"];
  const kinds = ["lamp", "kettle", "router", "chair", "drill", "speaker", "mixer", "heater", "camera", "scale"];
  let state = seed >>> 0;
  const next = (): number => {
    state = (Math.imul(state, 1103515245) + 12345) >>> 0;
    return state;
  };
  const names: string[] = [];
  for (let i = 0; i < n; i++) {
    const a = parts[next() % parts.length];
    const b = kinds[next() % kinds.length];
    names.push(`${a} ${b} ${100 + (next() % 900)}`);
  }
  return names;
}
