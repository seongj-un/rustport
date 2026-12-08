// Which functions throw and which change their parameters.

import { readFileSync } from "node:fs";

export function load(path: string): string {
  return readFileSync(path, "utf8");
}

export function safeLoad(path: string): string | null {
  try {
    return load(path);
  } catch {
    return null;
  }
}

export function strict(path: string): string {
  try {
    return load(path);
  } catch {
    throw new Error(`cannot read ${path}`);
  }
}

export function parseAll(texts: string[]): unknown[] {
  return texts.map((text) => JSON.parse(text));
}

export function fill(target: number[], value: number): void {
  target.push(value);
}

export function rename(user: { name: string }, name: string): void {
  user.name = name;
}

export function total(values: number[]): number {
  return values.reduce((sum, value) => sum + value, 0);
}
