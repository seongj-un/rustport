// Command-line parsing for the ledger tool (hand-written, no dependencies).

export type Command = "balance" | "register";
export type SortKey = "name" | "balance" | "count";

export interface Options {
  command: Command;
  file: string | null; // null: read standard input
  json: boolean;
  out: string | null;
  sort: SortKey | null;
  account: string | null;
}

export type ParseResult = { kind: "help" } | { kind: "run"; options: Options };

export class UsageError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "UsageError";
  }
}

export const HELP = `usage: ledger <balance|register> [options] [FILE]
Reads "DATE | KIND | ACCOUNT | AMOUNT | MEMO" lines from FILE or stdin ("-").
options: --sort name|balance|count, --account NAME, --json, --out FILE, -h/--help
`;

const COMMANDS: readonly Command[] = ["balance", "register"];
const SORT_KEYS: readonly SortKey[] = ["name", "balance", "count"];

const oneOf =
  <T extends string>(allowed: readonly T[]) =>
  (value: string): value is T =>
    (allowed as readonly string[]).includes(value);

const isCommand = oneOf(COMMANDS);
const isSortKey = oneOf(SORT_KEYS);

export function parseArgs(argv: readonly string[]): ParseResult {
  const positional: string[] = [];
  const flags: Omit<Options, "command" | "file"> = { json: false, out: null, sort: null, account: null };
  let i = 0;
  const valueOf = (name: string, inline: string | undefined): string => {
    const value = inline ?? argv[++i];
    if (value === undefined || value === "") throw new UsageError(`option ${name} needs a value`);
    return value;
  };

  for (; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--") {
      positional.push(...argv.slice(i + 1));
      break;
    }
    if (arg === "-h" || arg === "--help") return { kind: "help" };
    if (arg === "-" || !arg.startsWith("-")) {
      positional.push(arg);
      continue;
    }
    const eq = arg.indexOf("=");
    const name = eq < 0 ? arg : arg.slice(0, eq);
    const inline = eq < 0 ? undefined : arg.slice(eq + 1);
    switch (name) {
      case "--json":
        if (inline !== undefined) throw new UsageError("option --json takes no value");
        flags.json = true;
        break;
      case "--out":
        flags.out = valueOf(name, inline);
        break;
      case "--account":
        flags.account = valueOf(name, inline);
        break;
      case "--sort": {
        const key = valueOf(name, inline);
        if (!isSortKey(key)) throw new UsageError(`unknown sort key ${JSON.stringify(key)}`);
        flags.sort = key;
        break;
      }
      default:
        throw new UsageError(`unknown option ${name}`);
    }
  }

  const [command, file, ...extra] = positional;
  if (command === undefined) throw new UsageError("missing command");
  if (!isCommand(command)) throw new UsageError(`unknown command ${JSON.stringify(command)}`);
  if (extra.length > 0) throw new UsageError(`unexpected argument ${JSON.stringify(extra[0])}`);
  if (flags.sort !== null && command !== "balance") throw new UsageError("--sort only works with balance");
  return { kind: "run", options: { command, file: file === undefined || file === "-" ? null : file, ...flags } };
}
