// rustport partial conversion: the function comparison (docs/partial.md).
//
// usage: node partial_calls.mjs <linked copy> <calls.json> <bench seconds>
//
// `calls.json`: {"calls": {id: [recorded call]}, "functions": {id: {"file",
// "name", "export"}}}, the calls `partial_hooks.mjs capture` recorded in
// the cases. For each chosen function, each recorded call runs three ways
// on fresh copies of its arguments: the original (`__rustport_orig_<name>`,
// with every other chosen function it calls run as its original too;
// its answer must be the recorded one, or the call cannot be used), the
// linked function (its answer must be the original's: `same` or
// `different`) and the core alone (`ext.fN`: any answer but the original's
// value or exception is the core's failure, also where the linked function
// went back and hid it). A call whose original changed an argument in
// place fails (`args_changed`: the core would change a copy). Then each
// side is timed for about <bench seconds>, and `rustportEcho` once more,
// as one crossing of the boundary (`boundary_us`). Writes one JSON
// document to `calls-report.json` in the working folder, which must not
// exist yet; rustport reads that file and never stdout (issue #99): the
// core runs in this process and could print a report of its own, but the
// partial core check leaves it no way to make a file. `calls.json` holds
// the original's answers, so it is removed as soon as it is read, before
// the project or the core loads (Argus, PR #100: a core that could read it
// answered with the recorded results). What the project
// writes to stdout (a module printing when it is imported, a function
// logging) goes to stderr, where a failed comparison shows it.

import { readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";

import { MAX_ITEMS, canonical, decode, encode, thrown } from "./partial_values.mjs";

const JSONStringify = JSON.stringify;
const [linked, callsFile, benchText] = process.argv.slice(2);
const benchSeconds = Number(benchText);
if (!linked || !callsFile || !(benchSeconds > 0)) {
  process.stderr.write("usage: node partial_calls.mjs <linked copy> <calls.json> <bench seconds>\n");
  process.exit(2);
}
const SHOWN = 3;

// The report's file and its writer, taken before any project code runs.
const REPORT = "calls-report.json";
const writeReport = writeFileSync;
// From here on `process.stdout.write` (and so `console.log`) writes to
// stderr.
const stderrWrite = process.stderr.write.bind(process.stderr);
Object.defineProperty(process.stdout, "write", {
  value: (...args) => stderrWrite(...args),
  writable: true,
  configurable: true,
});

// The judge the linking code counts into (it reads it when it loads).
const judge = { fallbacks: {}, core_failed: {} };
Object.defineProperty(globalThis, Symbol.for("rustport.judge"), { value: judge, enumerable: false });
const input = JSON.parse(readFileSync(callsFile, "utf8"));
// Gone before any project code or the core runs; a failure ends the
// comparison with no report.
unlinkSync(callsFile);
const require = createRequire(path.join(linked, "__rustport_link.cjs"));
const link = require("./__rustport_link.cjs");

function outcome(f, args) {
  try {
    const value = f(...args);
    try {
      return { value: canonical(encode(value, [MAX_ITEMS])) };
    } catch {
      return { unencodable: true };
    }
  } catch (error) {
    return { raised: thrown(error) };
  }
}

function sameOutcome(a, b) {
  if (a.unencodable || b.unencodable) return false;
  if (a.raised || b.raised) return Boolean(a.raised && b.raised) && a.raised[0] === b.raised[0] && a.raised[1] === b.raised[1];
  return a.value === b.value;
}

function shownOutcome(o) {
  if (o.unencodable) return "(기록할 수 없는 값)";
  if (o.raised) return `${o.raised[0]}: ${o.raised[1]}`;
  return o.value.length > 200 ? `${o.value.slice(0, 200)}...` : o.value;
}

/** Adds `call` to the calls a report shows of one kind: the first SHOWN,
 * each once. A program that makes one call again and again would fill
 * every place with it, and a later call that goes wrong another way would
 * not be shown. */
function keep(shown, call) {
  if (shown.length >= SHOWN) return;
  const text = JSONStringify(call);
  if (!shown.some((kept) => JSONStringify(kept) === text)) shown.push(call);
}

/** Sum of a judge table's counts for `key`. */
function counts(table, key) {
  return { ...(table[key] ?? {}) };
}

function delta(after, before) {
  const out = {};
  for (const [why, n] of Object.entries(after)) {
    const d = n - (before[why] ?? 0);
    if (d > 0) out[why] = d;
  }
  return out;
}

function add(into, from) {
  for (const [why, n] of Object.entries(from)) into[why] = (into[why] ?? 0) + n;
}

/** Why the core's own answer to the call is a failure, or undefined. */
function coreFailure(answer, expected) {
  const [status, value] = answer;
  if (status === 0) {
    if (expected.raised) return "returned";
    let got;
    try {
      got = canonical(encode(value, [MAX_ITEMS]));
    } catch {
      return "value";
    }
    return got === expected.value ? undefined : "value";
  }
  if (status === 1) {
    if (!expected.raised) return "exception";
    if (value[0] !== expected.raised[0]) return "exception-class";
    if (value[1] !== expected.raised[1]) return "exception-message";
    return undefined;
  }
  if (status === 2) return value === "bind" ? "bind" : undefined;
  // A panic where the original threw stands for the exception the core
  // could not make.
  return expected.raised ? undefined : "panic";
}

function time(f, argsList, seconds) {
  let calls = 0;
  const start = process.hrtime.bigint();
  const limit = BigInt(Math.round(seconds * 1e9));
  let elapsed = 0n;
  do {
    for (const args of argsList) {
      try {
        f(...args);
      } catch {
        // The exception is part of the call.
      }
      calls += 1;
    }
    elapsed = process.hrtime.bigint() - start;
  } while (elapsed < limit);
  return Number(elapsed) / 1e3 / calls;
}

const functions = {};
const ext = link.ext;
// Every chosen function's module, its linked function, its original and
// its core, before any call: an original calls the other chosen functions
// through their stubs.
const reached = {};
for (const [id, f] of Object.entries(input.functions)) {
  try {
    await import(pathToFileURL(path.join(linked, f.file)).href);
  } catch (error) {
    functions[id] = { error: `${f.file} import: ${thrown(error).join(": ")}` };
    continue;
  }
  const found = link.lookup(id);
  const core = ext[f.export];
  if (found === undefined || typeof core !== "function") {
    functions[id] = { error: "연결 코드에 이 함수가 등록되지 않았습니다" };
    continue;
  }
  reached[id] = { found, core, export: f.export };
}
// The original program: while `original` runs, every stub's core answers
// with the original function's own result (its exception passes through
// the stub as it is), so an original calling another chosen function runs
// that one's original too, not its core.
const cores = Object.values(reached).map((r) => [r.export, r.core]);
const pure = Object.values(reached).map((r) => [r.export, (...args) => [0, r.found.original(...args)]]);
function asOriginal(run) {
  for (const [name, g] of pure) ext[name] = g;
  try {
    return run();
  } finally {
    for (const [name, g] of cores) ext[name] = g;
  }
}
for (const [id, { found, core }] of Object.entries(reached)) {
  // `compared`: the calls that say something of the core; compare fails
  // a function with none. The linked function differed, the core alone
  // returned a value (judged against the original's), or the core failed.
  // Not a call that only went back to the original (a lone surrogate,
  // its type, an exception or panic where the original threw): a core
  // that is still `todo!()` gives the same (docs/partial.md).
  // `original_differs`: those of `unusable` the original answers otherwise.
  const stats = {
    calls: 0, compared: 0, same: 0, different: 0, unusable: 0, original_differs: 0, fallbacks: {},
    core_failed: 0, core_failed_kinds: {},
    args_changed: 0, shown: [], core_failed_shown: [], args_changed_shown: [],
  };
  functions[id] = stats;
  const benchArgs = [];
  for (const call of input.calls[id] ?? []) {
    stats.calls += 1;
    if (call.unencodable) {
      stats.unusable += 1;
      continue;
    }
    if (call.mutated) {
      stats.args_changed += 1;
      keep(stats.args_changed_shown, { changed: call.mutated });
    }
    const recorded = call.raised ? { raised: call.raised } : { value: canonical(call.result) };
    const answered = asOriginal(() => outcome(found.original, call.args.map(decode)));
    if (!sameOutcome(answered, recorded)) {
      // The original answers otherwise outside the case (it reads
      // something the case set up): this call says nothing.
      stats.unusable += 1;
      stats.original_differs += 1;
      continue;
    }
    const before = { back: counts(judge.fallbacks, id), failed: counts(judge.core_failed, id) };
    const got = outcome(found.linked, call.args.map(decode));
    const back = delta(counts(judge.fallbacks, id), before.back);
    const judged = delta(counts(judge.core_failed, id), before.failed);
    add(stats.fallbacks, back);
    const same = sameOutcome(got, recorded);
    if (same) {
      stats.same += 1;
    } else {
      stats.different += 1;
      keep(stats.shown, { args: call.args.map((a) => canonical(a)).join(", ").slice(0, 300), expected: shownOutcome(recorded), got: shownOutcome(got) });
    }
    let kind = Object.keys(judged)[0];
    let answer;
    if (kind === undefined) {
      try {
        answer = core(...call.args.map(decode));
      } catch (error) {
        answer = [2, "bind"];
      }
      kind = coreFailure(answer, recorded);
    }
    const returned = answer !== undefined && answer[0] === 0;
    if (!same || returned || kind !== undefined) stats.compared += 1;
    if (kind !== undefined) {
      stats.core_failed += 1;
      stats.core_failed_kinds[kind] = (stats.core_failed_kinds[kind] ?? 0) + 1;
      keep(stats.core_failed_shown, { kind, args: call.args.map((a) => canonical(a)).join(", ").slice(0, 300), expected: shownOutcome(recorded) });
    }
    if (!call.mutated) benchArgs.push(call.args.map(decode));
  }
  if (benchArgs.length > 0) {
    const originalUs = asOriginal(() => time(found.original, benchArgs, benchSeconds));
    const rustUs = time(found.linked, benchArgs, benchSeconds);
    stats.bench = { original_us: originalUs, rust_us: rustUs, speedup: rustUs > 0 ? originalUs / rustUs : 0 };
  }
}

// One crossing: what the stub does around a core call that answers at once.
const echo = ext.rustportEcho;
const stub = (x) => {
  const answer = echo(x);
  if (answer[0] === 0) return answer[1];
  return x;
};
time(stub, [[1]], 0.05);
const boundaryUs = time(stub, [[1], [2.5], [-0]], Math.min(benchSeconds, 0.3));

// `wx`: a file already there (made by anything that ran before) fails the
// comparison instead of being taken as the report.
writeReport(REPORT, JSONStringify({ functions, boundary_us: boundaryUs }) + "\n", { flag: "wx" });
