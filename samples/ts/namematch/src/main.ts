// namematch: typo-tolerant matching of query names against a catalog.
//
//   node main.ts <catalog|-> <queries> [--limit N] [--threshold X] [--out FILE]
//   node main.ts --generate N --seed S <queries> [...]
//   node main.ts <catalog> --query TEXT [--limit N]
//
// The requests go through a small router (minihttp.ts) as a web service
// would; the computing core is matchcore.ts.
import { routes } from "./handlers.ts";
import { HttpError, Request } from "./minihttp.ts";
import { generated, readLines, save } from "./store.ts";

function usage(message: string): never {
  process.stderr.write(`namematch: ${message}\n`);
  process.stderr.write("usage: namematch <catalog|-> <queries> [--limit N] [--threshold X] [--out FILE]\n");
  process.exit(2);
}

function main(argv: string[]): number {
  const positional: string[] = [];
  const options = new Map<string, string>();
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg.startsWith("--")) {
      const value = argv[i + 1];
      if (value === undefined) usage(`${arg} needs a value`);
      options.set(arg.slice(2), value);
      i += 1;
    } else {
      positional.push(arg);
    }
  }
  for (const key of options.keys()) {
    if (!["limit", "threshold", "out", "query", "generate", "seed"].includes(key)) usage(`unknown option --${key}`);
  }
  const router = routes();
  let catalog: string[];
  let rest: string[];
  if (options.has("generate")) {
    catalog = generated(Number(options.get("generate")), Number(options.get("seed") ?? "7"));
    rest = positional;
  } else {
    if (positional.length === 0) usage("missing catalog file");
    catalog = readLines(positional[0]);
    rest = positional.slice(1);
  }
  const limit = options.get("limit") ?? "5";
  let res;
  if (options.has("query")) {
    const target = `/match?q=${encodeURIComponent(options.get("query") ?? "")}&limit=${limit}`;
    res = router.handle(new Request("POST", target, [...catalog, "--"]));
  } else {
    if (rest.length === 0) usage("missing queries file");
    const queries = readLines(rest[0]);
    const threshold = options.get("threshold") ?? "0.5";
    res = router.handle(new Request("POST", `/batch?limit=${limit}&threshold=${threshold}`, [...catalog, "--", ...queries]));
  }
  if (res.status !== 200) {
    process.stderr.write(`namematch: ${res.status} ${res.body}\n`);
    return 1;
  }
  const out = options.get("out");
  if (out !== undefined) {
    save(out, res.body);
    process.stdout.write(`saved ${out} (${router.count()} request)\n`);
  } else {
    process.stdout.write(res.body + "\n");
  }
  return 0;
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (err) {
  if (!(err instanceof HttpError)) throw err;
  process.stderr.write(`namematch: ${err.status} ${err.message}\n`);
  process.exitCode = 1;
}
