// An entry module: imports of every form and top-level statements.

import * as fs from "node:fs";
import process from "node:process";
import { fill, safeLoad as tryLoad } from "./util.ts";

function main(argv: string[]): number {
  const values: number[] = [];
  fill(values, argv.length);
  fs.writeFileSync("out.txt", String(values));
  return 0;
}

process.exitCode = main(process.argv.slice(2));
if (tryLoad("missing.txt") === null) process.stdout.write("none\n");
