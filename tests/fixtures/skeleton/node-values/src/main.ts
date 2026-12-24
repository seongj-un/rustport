// Issue #159: what `process` and `node:fs` give has a type, without
// `@types/node`.
import { appendFileSync, existsSync, readFileSync } from "node:fs";

const args = process.argv.slice(2);
const command = args[0];
const [, , path = "missing.txt", ...others] = process.argv;
const lines = readFileSync(0, "utf8").split("\n");
const there = existsSync(path);

function log(line: string) {
  return appendFileSync("log.txt", line);
}

function say(line: string) {
  return process.stdout.write(line + "\n");
}

function longest(texts: string[]): string {
  return texts.reduce((a, b) => (b.length > a.length ? b : a), "");
}

function option(at: number) {
  return process.argv[at + 2];
}

function fail(message: string) {
  console.error(message);
  return process.exit(2);
}

say(`${command ?? "none"} ${others.length} ${there} ${path} ${longest(lines)} ${option(1) ?? "-"}`);
if (there) log("seen\n");
if (args.length > 5) fail("too many");
