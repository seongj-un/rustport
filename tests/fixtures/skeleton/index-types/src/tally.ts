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
// Types that hold themselves: alone, through an alias, through an interface.
export interface Tree { [name: string]: Tree }
export interface Dir { [name: string]: Entries }
export type Entries = Dir[];
export interface Next { (ctx: Ctx, next: Next): string }
export interface Ctx { path: string; next: Next | null }

// A member that must not be there.
export interface Url { url: string; host?: never }

export function show(url: Url): string {
  return url.url;
}

export function leaves(tree: Tree): number {
  const inner = Object.values(tree);
  return inner.length === 0 ? 1 : inner.reduce((sum, t) => sum + leaves(t), 0);
}

export function files(dir: Dir): string[] {
  return Object.keys(dir).flatMap((name) => [name, ...dir[name].flatMap(files)]);
}

export function walk(ctx: Ctx): string {
  return ctx.next === null ? ctx.path : ctx.next(ctx, (last) => last.path + "!");
}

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
