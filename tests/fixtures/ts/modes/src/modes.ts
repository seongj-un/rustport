// Every form of permission bits the reviews of PR #33, #36, #38 and #40
// raised (issue #41): where `writeFileSync`, `appendFileSync` and
// `mkdirSync` get their mode from, as the frontend records it.
import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import * as fs from "node:fs";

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
