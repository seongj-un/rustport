import { readFile } from "node:fs/promises";

async function total(path: string): Promise<number> {
  let sum = 0;
  for (const line of (await readFile(path, "utf8")).trim().split("\n")) {
    if (Number.isNaN(Number(line))) throw new Error(`not a number: ${line}`);
    sum += Number(line);
  }
  return sum;
}

async function main(): Promise<void> {
  for (const path of process.argv.slice(2)) {
    console.log(`${path}: ${await total(path)}`);
  }
}

main();
