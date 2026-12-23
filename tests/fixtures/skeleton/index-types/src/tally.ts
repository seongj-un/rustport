export type Kind = "word" | "digit";
export type Counts = Record<string, number>;
export type ByKind = Record<Kind, number>;
export interface Lines { [word: string]: number[] }
export interface Table<T> { [key: string]: T }
export interface Compare { (a: string, b: string): number }
export interface Row { word: string; count: number }
export type Level = 1 | 2;
export type Marks = Record<Level, string>;
export interface Same { <T>(value: T): T }

export function tally(words: string[]): Counts {
  const out: Counts = {};
  for (const word of words) out[word] = (out[word] ?? 0) + 1;
  return out;
}

export function lines(text: string): Lines {
  const out: Lines = {};
  text.split("\n").forEach((line, i) => {
    for (const word of line.split(" ")) (out[word] ??= []).push(i + 1);
  });
  return out;
}

export function kinds(words: string[]): ByKind {
  const out: ByKind = { word: 0, digit: 0 };
  for (const word of words) out[/^\d+$/.test(word) ? "digit" : "word"] += 1;
  return out;
}

export function rows(counts: { [word: string]: number }, by: Compare): Row[] {
  return Object.keys(counts).sort(by).map((word) => ({ word, count: counts[word] }));
}
