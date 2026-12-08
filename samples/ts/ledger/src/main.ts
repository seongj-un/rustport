// Entry point: argument handling, file I/O and exit codes.

import { readFileSync, writeFileSync } from "node:fs";
import process from "node:process";
import { HELP, UsageError, parseArgs } from "./cli.ts";
import type { Options } from "./cli.ts";
import { Ledger, LedgerError } from "./ledger.ts";
import { buildSummary, registerEntry, registerRows, renderBalances, renderRegister, toJson } from "./report.ts";

function readInput(file: string | null): string {
  try {
    return readFileSync(file ?? 0, "utf8");
  } catch {
    throw new LedgerError(`cannot read ${file ?? "standard input"}`);
  }
}

function writeOutput(path: string, content: string): void {
  try {
    writeFileSync(path, content);
  } catch {
    throw new LedgerError(`cannot write ${path}`);
  }
}

function run(options: Options): string {
  const ledger = Ledger.parse(readInput(options.file));
  const summary = buildSummary(ledger, options.sort ?? "name", options.account);
  let output: string;
  if (options.command === "balance") {
    output = options.json ? toJson(summary) : renderBalances(summary);
  } else {
    const rows = registerRows(ledger, options.account);
    output = options.json ? toJson(rows.map(registerEntry)) : renderRegister(rows);
  }
  if (options.out !== null) writeOutput(options.out, toJson(summary));
  return output;
}

function main(argv: string[]): number {
  try {
    const parsed = parseArgs(argv);
    if (parsed.kind === "help") {
      process.stdout.write(HELP);
      return 0;
    }
    process.stdout.write(run(parsed.options));
    if (parsed.options.out !== null) process.stderr.write(`ledger: wrote ${parsed.options.out}\n`);
    return 0;
  } catch (err) {
    if (err instanceof UsageError) {
      process.stderr.write(`ledger: ${err.message} (see --help)\n`);
      return 2;
    }
    if (err instanceof LedgerError) {
      process.stderr.write(`ledger: ${err.message}\n`);
      return 1;
    }
    process.stderr.write(`ledger: internal error: ${err instanceof Error ? err.message : String(err)}\n`);
    return 1;
  }
}

process.exitCode = main(process.argv.slice(2));
