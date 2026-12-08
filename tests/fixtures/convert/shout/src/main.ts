// Prints each argument in capitals with "!", one per line, and the count on
// stderr. No arguments: exit code 1.

import process from "node:process";

function shout(word: string): string {
  return word.toUpperCase() + "!";
}

function main(args: string[]): number {
  for (const arg of args) process.stdout.write(shout(arg) + "\n");
  process.stderr.write(`${args.length} words\n`);
  return args.length === 0 ? 1 : 0;
}

process.exitCode = main(process.argv.slice(2));
