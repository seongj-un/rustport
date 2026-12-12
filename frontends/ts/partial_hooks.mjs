// rustport partial conversion: what a case's run records (docs/partial.md).
//
//   node --import=<file URL of this>?mode=<mode>&record=<name> <program...>
//
// Loaded before the program (`--import`); writes one JSON record named
// <name> into the case's working folder when the process exits. Modes:
//
// - observe: the program is a copy whose functions call
//   `globalThis[Symbol.for("rustport.hooks")].watch` (partial_link.mjs
//   observe). Per function: the calls, the shapes of their arguments (for
//   `suggest`'s argument types, every call while it can be written) and
//   the parameters whose argument a call changed in place (the argument
//   written before and after the call).
// - capture: the same watch on the chosen functions; their arguments and
//   result or exception, up to MAX_CALLS calls per function, for the
//   function comparison, and the changed arguments.
// - run: the linked program. The linking code counts the calls that went
//   back to the original, and judges the core on each (`fallbacks`,
//   `core_failed`), into the object this puts at
//   `globalThis[Symbol.for("rustport.judge")]`.
//
// A record is written only at exit (`process.on("exit")`): a run killed by
// a signal leaves none, and rustport then fails the case closed.

import { writeFileSync } from "node:fs";
import path from "node:path";

import { MAX_ITEMS, Unencodable, canonical, encode, shape, thrown } from "./partial_values.mjs";

const MAX_CALLS = 200;
/** New argument-type combinations written per function. */
const MAX_COMBOS = 64;

const params = new URL(import.meta.url).searchParams;
const mode = params.get("mode");
const record = params.get("record");
if (!["observe", "capture", "run"].includes(mode) || !record || record.includes("/") || record.startsWith("..")) {
  process.stderr.write("partial_hooks: bad mode or record name\n");
  process.exit(70);
}
const where = path.join(process.cwd(), record);
const JSONStringify = JSON.stringify;
const ReflectApply = Reflect.apply;
const ObjectDefineProperty = Object.defineProperty;
const SymbolFor = Symbol.for;
const processOn = process.on.bind(process);

// One budget of written values for the whole run (arguments before and
// after each call); past it the run stops checking and says so.
const budget = [MAX_ITEMS * 20];
let stopped = false;

const types = {}; // id -> { calls, written, combos: Set }
const mutated = {}; // id -> Set of parameter names
const calls = {}; // id -> [entries]
const judge = { fallbacks: {}, core_failed: {} };

function spend(f) {
  if (stopped) return undefined;
  const per = [MAX_ITEMS];
  try {
    const out = f(per);
    budget[0] -= MAX_ITEMS - per[0];
    if (budget[0] < 0) stopped = true;
    return out;
  } catch (e) {
    if (e instanceof Unencodable) return null;
    throw e;
  }
}

/** Calls `original` as the program called the watched function. */
function watch(id, original, self, args, names) {
  const before = spend((b) => {
    const out = [];
    for (let i = 0; i < args.length; i++) out.push(encode(args[i], b));
    return out;
  });
  if (mode === "observe") {
    const seen = types[id] ?? (types[id] = { calls: 0, written: 0, combos: new Set(), closed: false });
    seen.calls += 1;
    if (!seen.closed) {
      const combo = spend((b) => {
        const out = [];
        for (let i = 0; i < names.length; i++) out.push(shape(args[i], b));
        return JSONStringify(out);
      });
      if (combo === null || combo === undefined || (!seen.combos.has(combo) && seen.combos.size >= MAX_COMBOS)) {
        seen.closed = true;
      } else {
        seen.combos.add(combo);
        seen.written += 1;
      }
    }
  }
  let result;
  let error;
  let raised = false;
  try {
    result = ReflectApply(original, self, args);
  } catch (e) {
    raised = true;
    error = e;
  }
  if (before !== null && before !== undefined) {
    const after = spend((b) => {
      const out = [];
      for (let i = 0; i < args.length; i++) out.push(encode(args[i], b));
      return out;
    });
    const changed = [];
    if (after !== null && after !== undefined) {
      for (let i = 0; i < before.length && i < names.length; i++) {
        if (canonical(before[i]) !== canonical(after[i])) changed.push(names[i]);
      }
    }
    if (changed.length > 0) {
      const set = mutated[id] ?? (mutated[id] = new Set());
      for (const n of changed) set.add(n);
    }
    if (mode === "capture") {
      const list = calls[id] ?? (calls[id] = []);
      if (list.length < MAX_CALLS) {
        const entry = { args: before };
        if (raised) {
          entry.raised = thrown(error);
        } else {
          const value = spend((b) => encode(result, b));
          if (value === null || value === undefined) entry.unencodable = "result";
          else entry.result = value;
        }
        if (changed.length > 0) entry.mutated = changed;
        list.push(entry);
      }
    }
  } else if (mode === "capture") {
    const list = calls[id] ?? (calls[id] = []);
    if (list.length < MAX_CALLS) list.push({ unencodable: "arguments" });
  }
  if (raised) throw error;
  return result;
}

ObjectDefineProperty(globalThis, SymbolFor("rustport.hooks"), { value: { watch }, enumerable: false });
if (mode === "run") {
  ObjectDefineProperty(globalThis, SymbolFor("rustport.judge"), { value: judge, enumerable: false });
}

processOn("exit", () => {
  let out;
  if (mode === "observe") {
    const t = {};
    for (const [id, seen] of Object.entries(types)) {
      t[id] = { calls: seen.calls, written: seen.written, combos: [...seen.combos].map((c) => JSON.parse(c)) };
    }
    const m = {};
    for (const [id, set] of Object.entries(mutated)) m[id] = [...set].sort();
    out = { types: t, mutated: m, stopped };
  } else if (mode === "capture") {
    const m = {};
    for (const [id, set] of Object.entries(mutated)) m[id] = [...set].sort();
    out = { calls, mutated: m, stopped };
  } else {
    out = judge;
  }
  writeFileSync(where, JSONStringify(out));
});
