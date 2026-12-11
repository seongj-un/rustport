// Every form of permission bits the reviews of PR #33, #36, #38 and #40
// raised (issue #41): where `writeFileSync`, `appendFileSync` and
// `mkdirSync` get their mode from, as the frontend records it.
import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import * as fs from "node:fs";
import { add, makeDir, save } from "./fsexports";

type Encoding = "utf8" | "latin1";
type Enc = BufferEncoding;
interface Config {
  dirMode: number;
  secret: boolean;
}
interface WriteOptions {
  encoding?: BufferEncoding;
  mode?: number;
  flag?: string;
}

const FILE_MODE = 0o640;
const PERM_FILE = 0o600;
const OPTS = { mode: 0o640 };
const flagMode = Math.random() > 2 ? "a" : "w";

mkdirSync("out", { mode: 0o700 });

// A mode the answer must pass.

export function localNumber(dir: string): void {
  const dirMode = 0o700;
  mkdirSync(dir, dirMode);
}

export function conditionalObject(dir: string, secret: boolean): void {
  const opts = secret ? { mode: 0o700 } : {};
  mkdirSync(dir, opts);
}

export function conditionalWrite(path: string, secret: boolean): void {
  const opts = secret ? { mode: 0o600 } : {};
  writeFileSync(path, "x", opts);
}

export function parameter(dir: string, perm: number): void {
  mkdirSync(dir, perm);
}

export function laterAssignment(dir: string, secret: boolean): void {
  const opts: { recursive: boolean; mode?: number } = { recursive: true };
  if (secret) opts.mode = 0o700;
  mkdirSync(dir, opts);
}

export function member(dir: string, cfg: Config): void {
  mkdirSync(dir, cfg.dirMode);
}

export function memberOption(dir: string, cfg: Config): void {
  mkdirSync(dir, { recursive: true, mode: cfg.dirMode });
}

export function localShorthand(path: string, mode: number): void {
  const opts = { mode };
  writeFileSync(path, "x", opts);
}

export function localShorthandLast(path: string, mode: number): void {
  const opts = { encoding: "utf8", mode };
  writeFileSync(path, "x", opts);
}

export function conditionalMode(path: string, secret: boolean): void {
  const mode = secret ? 0o600 : 0o644;
  writeFileSync(path, "x", { mode });
}

export function boundLiteral(path: string): void {
  const mode = 0o600;
  writeFileSync(path, "x", { mode });
}

export function literal(path: string): void {
  writeFileSync(path, "x", { mode: 0o600 });
}

export function numberMode(dir: string): void {
  mkdirSync(dir, 0o700);
}

export function stringMode(dir: string): void {
  mkdirSync(dir, "700");
}

export function conditionalParameter(dir: string, secret: boolean, perm: number): void {
  mkdirSync(dir, secret ? { mode: perm } : {});
}

export function reassigned(path: string, secret: boolean): void {
  let m = 0o600;
  if (secret) m = 0o400;
  writeFileSync(path, "x", { mode: m });
}

export function flagOptions(path: string, opts: { flag: string }): void {
  writeFileSync(path, "x", opts);
}

export function recursiveOptions(dir: string, opts: { recursive: boolean }): void {
  mkdirSync(dir, opts);
}

export function twoCalls(path: string): void {
  writeFileSync(path, "x", { mode: 0o600 });
  mkdirSync(path + "d", { mode: 448 });
}

export function camelName(path: string, fileMode: number): void {
  writeFileSync(path, "x", { mode: fileMode, flag: "w" });
}

export function constantName(path: string): void {
  writeFileSync(path, "x", { mode: FILE_MODE });
}

export function boundConstant(path: string): void {
  const fileMode = PERM_FILE;
  writeFileSync(path, "x", { mode: fileMode });
}

export function localOptionsName(path: string, fileMode: number): void {
  const opts = { mode: fileMode };
  writeFileSync(path, "x", opts);
}

export function constantOptions(path: string): void {
  writeFileSync(path, "x", OPTS);
}

export function made(dir: string): void {
  mkdirSync(dir, makeOptions());
}

function makeOptions(): { recursive: boolean; mode?: number } {
  return { recursive: true };
}

export class Store {
  save(path: string): void {
    appendFileSync(path, "x", { mode: 0o600 });
  }
}

// No mode: the answer passes `None`.

export function chosenEncoding(path: string, latin: boolean): void {
  const enc = latin ? "latin1" : "utf8";
  writeFileSync(path, "x", enc);
}

export function fieldEncoding(path: string, o: WriteOptions): void {
  const enc = o.encoding ?? "utf8";
  appendFileSync(path, "x", enc);
}

export function aliasEncoding(path: string, enc: Encoding): void {
  writeFileSync(path, "x", enc);
}

export function nodeAliasEncoding(path: string, enc: Enc): void {
  writeFileSync(path, "x", enc);
}

export function destructuredEncoding(path: string, { encoding }: WriteOptions): void {
  writeFileSync(path, "x", encoding);
}

export function chosenFlag(path: string, append: boolean): void {
  writeFileSync(path, "x", append ? { flag: "a" } : { flag: "w" });
}

export function chosenRecursive(dir: string, deep: boolean): void {
  mkdirSync(dir, deep ? { recursive: true } : undefined);
}

export function flagNamedMode(path: string): void {
  const mode = path.endsWith(".log") ? "a" : "w";
  writeFileSync(path, "x", { flag: mode });
}

export function constantFlag(path: string): void {
  writeFileSync(path, "x", { flag: flagMode });
}

export function loggedMode(path: string): void {
  const mode = "fast";
  console.log({ mode });
  writeFileSync(path, "x");
}

export function dataMode(path: string, mode: number, count: number): void {
  writeFileSync(path, JSON.stringify({ mode, count }));
}

export function stateMode(path: string): void {
  let mode = 0;
  mode = 1;
  writeFileSync(path, String(mode));
}

export function noOptions(dir: string): void {
  fs.mkdirSync(dir, { recursive: true });
}

// Issue #43: "no mode" only where it is proven; what cannot be followed
// keeps a name or is unknown.
export function recordOptions(path: string): void {
  const opts: Record<string, number> = { mode: 0o600 };
  writeFileSync(path, "x", opts);
}

export function recordLater(path: string, secret: boolean): void {
  const opts: Record<string, any> = {};
  if (secret) opts.mode = 0o600;
  writeFileSync(path, "x", opts);
}

interface LooseOptions {
  flag?: string;
  [key: string]: unknown;
}

export function looseOptions(path: string): void {
  const opts: LooseOptions = { flag: "w", mode: 0o600 };
  writeFileSync(path, "x", opts);
}

export function emptyTypeOptions(path: string): void {
  const opts: {} = { mode: 0o600 };
  writeFileSync(path, "x", opts);
}

export function indexParameter(dir: string, opts: Record<string, unknown>): void {
  mkdirSync(dir, opts);
}

export function envMode(dir: string): void {
  const dirMode = +process.env.DIR_MODE!;
  mkdirSync(dir, dirMode);
}

export function argvMode(dir: string): void {
  mkdirSync(dir, process.argv[3]!);
}

export function argvLocal(dir: string): void {
  const dirMode = process.argv[3]!;
  mkdirSync(dir, dirMode);
}

export function aliasWrite(path: string): void {
  const write = fs.writeFileSync;
  write(path, "x", { mode: 0o600 });
}

export function renamedMkdir(dir: string): void {
  const { mkdirSync: mk } = fs;
  mk(dir, { mode: 0o700 });
}

export function destructuredMkdir(dir: string): void {
  const { mkdirSync } = fs;
  mkdirSync(dir, { mode: 0o700 });
}

function withLock(f: (path: string, key: string) => void): (path: string, key: string) => void {
  return f;
}

export const saveKey = withLock((path: string, key: string) => writeFileSync(path, key, { mode: 0o600 }));

export function castEncoding(path: string, text: string): void {
  const value: unknown = JSON.parse(text);
  writeFileSync(path, "x", value as BufferEncoding);
}

export function castEncodingLocal(path: string): void {
  const enc = process.env.ENC as BufferEncoding;
  writeFileSync(path, "x", enc);
}

export function compoundMode(dir: string, secret: boolean): void {
  let mode = 0o755;
  if (secret) mode &= ~0o077;
  mkdirSync(dir, mode);
}

export class Vault {
  constructor(dir: string) {
    mkdirSync(dir, { mode: 0o700 });
  }
}

// Issue #45: calls counted from the syntax tree. Same-named calls that
// resolve to the project are not fs; ones that resolve nowhere are
// unknown. Comments and type annotations are no calls:
// mkdirSync(dir) writeFileSync(path, "x")
export class Disk {
  writeFileSync(path: string, data: string): void {
    void path;
    void data;
  }
}

export function injected(path: string, deps: { writeFileSync(p: string, d: string): void }): void {
  deps.writeFileSync(path, "x");
}

export function diskWrite(path: string, disk: Disk): void {
  disk.writeFileSync(path, "x");
}

export class Store2 {
  store: Disk = new Disk();
  save(path: string): void {
    this.store.writeFileSync(path, "x");
  }
}

export function anyDeps(path: string, deps: any): void {
  deps.writeFileSync(path, "x");
}

export function commented(path: string): void {
  // mkdirSync(path) is not needed here
  writeFileSync(path, "x", { mode: 0o600 });
}

// A call outside the project: the project names in it.
export function parsedMode(dir: string, text: string): void {
  mkdirSync(dir, parseInt(text, 8));
}

export function numberOption(dir: string, text: string): void {
  mkdirSync(dir, { recursive: true, mode: Number(text) });
}

// A computed key or a `mode` accessor: unknown.
export function computedKey(dir: string, key: string): void {
  mkdirSync(dir, { [key]: 0o700 });
}

export function accessorMode(dir: string): void {
  mkdirSync(dir, {
    get mode() {
      return 0o700;
    },
  });
}

// `fs` functions not called by a name: outside v1.
export function elementCall(dir: string): void {
  fs["mkdirSync"](dir, { mode: 0o700 });
}

export function commaCall(dir: string): void {
  (0, fs.mkdirSync)(dir, { mode: 0o700 });
}

export function typedParameter(dir: string, mk: typeof fs.mkdirSync): void {
  mk(dir, { mode: 0o700 });
}

export function passedValue(paths: string[]): void {
  paths.forEach((p) => p);
  [writeFileSync].forEach((w) => w);
}

export function storedValue(): { mkdirSync: unknown } {
  return { mkdirSync };
}

export function letAlias(path: string): void {
  let w = fs.writeFileSync;
  w(path, "x", { mode: 0o600 });
}

// Issue #47: a local, a destructured name or an `any` property named like
// an fs function is not a project function: unknown, or no mode where
// none is proven.
export function destructuredDeps(path: string, deps: any): void {
  const { writeFileSync } = deps;
  writeFileSync(path, "x", { mode: 0o600 });
}

export function aliasedDeps(path: string, deps: any): void {
  const writeFileSync = deps.writeFileSync;
  writeFileSync(path, "x", { mode: 0o600 });
}

export function anyMember(path: string, deps: { writeFileSync: any }): void {
  deps.writeFileSync(path, "x", { mode: 0o600 });
}

export function anyDepsPlain(path: string, deps: any): void {
  deps.writeFileSync(path, "x", "utf8");
}

export function defaultFs(path: string, io = fs): void {
  const { writeFileSync } = io;
  writeFileSync(path, "x");
}

// A project function by its type: a local arrow function, a property
// typed as a function.
export function localWriter(path: string): void {
  const writeFileSync = (p: string, d: string): void => {
    void p;
    void d;
  };
  writeFileSync(path, "x");
}

export function typedMember(path: string, deps: { mkdirSync: (p: string) => void }): void {
  deps.mkdirSync(path);
}

// The fs module as a value, and an alias chain longer than the frontend
// follows: outside v1.
export function moduleValue(dir: string): void {
  const f = fs;
  f.mkdirSync(dir);
  const holder = { fs };
  void holder;
}

export function longAlias(dir: string): void {
  const a1 = fs.mkdirSync;
  const a2 = a1;
  const a3 = a2;
  const a4 = a3;
  const a5 = a4;
  const a6 = a5;
  const a7 = a6;
  const a8 = a7;
  const a9 = a8;
  a9(dir);
}

// A type computation is no value: no stop.
export type WriteArgs = Parameters<typeof writeFileSync>[2];
export function typedOptions(path: string, opts: WriteArgs): void {
  void opts;
  writeFileSync(path, "x", { mode: 0o600 });
}

// An environment variable inside a call outside the project: its name.
export function envParsed(dir: string): void {
  mkdirSync(dir, parseInt(process.env.DIR_MODE ?? "700", 8));
}

export function envPlus(dir: string): void {
  mkdirSync(dir, +process.env.DIR_MODE!);
}

// Spread arguments may hold the options: unknown.
export function spreadArgs(args: [string, string, { mode: number }]): void {
  writeFileSync(...args);
}

// fs functions re-exported or exported as a `const` by a project module.
export function reexported(path: string, dir: string): void {
  save(path, "x", { mode: 0o600 });
  add(path, "y", { mode: 0o640 });
  makeDir(dir, { mode: 0o700 });
}

// Spreads of a member at every level: each initializer followed once.
export function spreadChain(dir: string): void {
  const p0 = { a: { mode: 0o700 } };
  const p1 = { a: { ...p0.a, ...p0.a, ...p0.a, ...p0.a, ...p0.a, ...p0.a, ...p0.a, ...p0.a, ...p0.a, ...p0.a, ...p0.a, ...p0.a } };
  const p2 = { a: { ...p1.a, ...p1.a, ...p1.a, ...p1.a, ...p1.a, ...p1.a, ...p1.a, ...p1.a, ...p1.a, ...p1.a, ...p1.a, ...p1.a } };
  const p3 = { a: { ...p2.a, ...p2.a, ...p2.a, ...p2.a, ...p2.a, ...p2.a, ...p2.a, ...p2.a, ...p2.a, ...p2.a, ...p2.a, ...p2.a } };
  const p4 = { a: { ...p3.a, ...p3.a, ...p3.a, ...p3.a, ...p3.a, ...p3.a, ...p3.a, ...p3.a, ...p3.a, ...p3.a, ...p3.a, ...p3.a } };
  const p5 = { a: { ...p4.a, ...p4.a, ...p4.a, ...p4.a, ...p4.a, ...p4.a, ...p4.a, ...p4.a, ...p4.a, ...p4.a, ...p4.a, ...p4.a } };
  const p6 = { a: { ...p5.a, ...p5.a, ...p5.a, ...p5.a, ...p5.a, ...p5.a, ...p5.a, ...p5.a, ...p5.a, ...p5.a, ...p5.a, ...p5.a } };
  const p7 = { a: { ...p6.a, ...p6.a, ...p6.a, ...p6.a, ...p6.a, ...p6.a, ...p6.a, ...p6.a, ...p6.a, ...p6.a, ...p6.a, ...p6.a } };
  mkdirSync(dir, p7.a);
}

// Each name assigned three more times: followed once per name, or 4^14
// walks.
export function chain(dir: string, n: number): void {
  let m0 = 0o700;
  let m1 = m0; if (n > 1) m1 = m0; if (n > 2) m1 = m0; if (n > 3) m1 = m0;
  let m2 = m1; if (n > 1) m2 = m1; if (n > 2) m2 = m1; if (n > 3) m2 = m1;
  let m3 = m2; if (n > 1) m3 = m2; if (n > 2) m3 = m2; if (n > 3) m3 = m2;
  let m4 = m3; if (n > 1) m4 = m3; if (n > 2) m4 = m3; if (n > 3) m4 = m3;
  let m5 = m4; if (n > 1) m5 = m4; if (n > 2) m5 = m4; if (n > 3) m5 = m4;
  let m6 = m5; if (n > 1) m6 = m5; if (n > 2) m6 = m5; if (n > 3) m6 = m5;
  let m7 = m6; if (n > 1) m7 = m6; if (n > 2) m7 = m6; if (n > 3) m7 = m6;
  let m8 = m7; if (n > 1) m8 = m7; if (n > 2) m8 = m7; if (n > 3) m8 = m7;
  let m9 = m8; if (n > 1) m9 = m8; if (n > 2) m9 = m8; if (n > 3) m9 = m8;
  let m10 = m9; if (n > 1) m10 = m9; if (n > 2) m10 = m9; if (n > 3) m10 = m9;
  let m11 = m10; if (n > 1) m11 = m10; if (n > 2) m11 = m10; if (n > 3) m11 = m10;
  let m12 = m11; if (n > 1) m12 = m11; if (n > 2) m12 = m11; if (n > 3) m12 = m11;
  let m13 = m12; if (n > 1) m13 = m12; if (n > 2) m13 = m12; if (n > 3) m13 = m12;
  let m14 = m13; if (n > 1) m14 = m13; if (n > 2) m14 = m13; if (n > 3) m14 = m13;
  mkdirSync(dir, m14);
}

// PR #70 review: a mode made with an operator, and writes in an arrow
// function.
export function optionDefault(path: string, o: WriteOptions): void {
  writeFileSync(path, "x", { mode: o.mode ?? 0o600 });
}

export function orMode(dir: string, perm: number): void {
  mkdirSync(dir, perm | 0o100);
}

export function arrowWrite(paths: string[]): void {
  paths.forEach((p) => writeFileSync(p, "x", { mode: 0o600 }));
}

export function functionWrite(paths: string[]): void {
  paths.forEach(function (p) {
    writeFileSync(p, "x");
  });
}

// Issue #71: the most bits a call can give. A constant expression, a
// branch with no mode (the default), a module variable another function
// assigns, one another function increments.
export function computedConstant(dir: string): void {
  mkdirSync(dir, 0o777 & ~0o022);
}

export function maybeMode(path: string, secret: boolean): void {
  writeFileSync(path, "x", { mode: secret ? 0o600 : undefined });
}

let sharedMode = 0o600;
export function widen(): void {
  sharedMode = 0o640;
}

export function sharedLet(path: string): void {
  writeFileSync(path, "x", { mode: sharedMode });
}

let counted = 0o600;
export function bump(): void {
  counted++;
}

export function countedLet(path: string): void {
  writeFileSync(path, "x", { mode: counted });
}

export function sharedOr(path: string): void {
  writeFileSync(path, "x", { mode: sharedMode | 0o004 });
}

export function loopModes(dir: string): void {
  for (const mode of [0o755, 0o644]) {
    writeFileSync(`${dir}/${mode}`, "x", { mode });
  }
}

var twice = 0o600;
var twice = 0o644;
export function declaredTwice(path: string): void {
  writeFileSync(path, "x", { mode: twice });
}

export function shorthandSet(path: string, o: { mode: number }): void {
  let mode = 0o644;
  ({ mode } = o);
  writeFileSync(path, "x", { mode });
}

export function shorthandDefault(path: string, o: { mode?: number }): void {
  let mode = 0o644;
  ({ mode = 0o777 } = o);
  writeFileSync(path, "x", { mode });
}

export function shorthandNested(path: string, o: { inner: { mode: number } }): void {
  let mode = 0o644;
  ({ inner: { mode } } = o);
  writeFileSync(path, "x", { mode });
}
