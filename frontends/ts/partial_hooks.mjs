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
const aliased = new Set(); // ids that returned an object their arguments reach
const aliasChecked = {}; // id -> calls checked for it

const ObjectGetPrototypeOf = Object.getPrototypeOf;
const ObjectGetOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
const ReflectOwnKeys = Reflect.ownKeys;
const ArrayIsArray = Array.isArray;
const ArrayPrototype = Array.prototype;
const ObjectPrototype = Object.prototype;
const MapPrototype = Map.prototype;
const MapForEach = Map.prototype.forEach;
const SetCtor = Set;
const SetHas = Set.prototype.has;
const SetAdd = Set.prototype.add;
const SetForEach = Set.prototype.forEach;
const SetSize = Object.getOwnPropertyDescriptor(Set.prototype, "size").get;

/** Adds to `found` every array, plain object (prototype `Object.prototype`
 * or null) and Map that `v` is or holds, the kinds that cross the
 * boundary and a caller can change; values only, getters are not run. */
function mutableParts(v, b, found) {
  b[0] -= 1;
  if (b[0] < 0) throw new Unencodable("too large");
  if (v === null || typeof v !== "object" || ReflectApply(SetHas, found, [v])) return;
  const proto = ObjectGetPrototypeOf(v);
  if (ArrayIsArray(v) && proto === ArrayPrototype) {
    ReflectApply(SetAdd, found, [v]);
    for (let i = 0; i < v.length; i++) {
      const d = ObjectGetOwnPropertyDescriptor(v, i);
      if (d !== undefined && "value" in d) mutableParts(d.value, b, found);
    }
  } else if (proto === MapPrototype) {
    ReflectApply(SetAdd, found, [v]);
    ReflectApply(MapForEach, v, [(value, key) => {
      mutableParts(key, b, found);
      mutableParts(value, b, found);
    }]);
  } else if (proto === ObjectPrototype || proto === null) {
    ReflectApply(SetAdd, found, [v]);
    for (const key of ReflectOwnKeys(v)) {
      const d = ObjectGetOwnPropertyDescriptor(v, key);
      if (d !== undefined && "value" in d) mutableParts(d.value, b, found);
    }
  }
}

// The values the last `spend` walked.
let lastSpent = 0;

/** The properties of the plain objects in a written value (each costs the
 * addon a descriptor read or a property set, more than an item). */
function fieldsOf(e) {
  let n = 0;
  const stack = [e];
  while (stack.length > 0) {
    const v = stack.pop();
    switch (v[0]) {
      case "array":
        for (const item of v[1]) stack.push(item);
        break;
      case "map":
        for (const [k, x] of v[1]) stack.push(k, x);
        break;
      case "object":
      case "nullobject":
        n += v[1].length;
        for (const [, x] of v[1]) stack.push(x);
        break;
      default:
        break;
    }
  }
  return n;
}

function spend(f) {
  if (stopped) return undefined;
  const per = [MAX_ITEMS];
  try {
    const out = f(per);
    lastSpent = MAX_ITEMS - per[0];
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
  const argValues = before !== null && before !== undefined ? lastSpent : undefined;
  if (mode === "observe") {
    const seen = types[id] ?? (types[id] = { calls: 0, written: 0, combos: new Set(), closed: false, counted: 0, values: 0, fields: 0 });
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
  // What the arguments reach, on each function's first MAX_CALLS calls
  // until one returned a part of it (Python's `aliased`, issue #94).
  let reach;
  if (mode === "observe" && !ReflectApply(SetHas, aliased, [id]) && (aliasChecked[id] ?? 0) < MAX_CALLS) {
    reach = spend((b) => {
      const found = new SetCtor();
      for (let i = 0; i < args.length; i++) mutableParts(args[i], b, found);
      return found;
    });
    if (reach !== null && reach !== undefined) aliasChecked[id] = (aliasChecked[id] ?? 0) + 1;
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
  // The values the call's arguments and result held, what the boundary
  // reads and makes (suggest's crossing cost), on each function's first
  // MAX_CALLS calls whose values could be written.
  const seen = mode === "observe" ? types[id] : undefined;
  if (seen !== undefined && argValues !== undefined && seen.counted < MAX_CALLS) {
    let fields = 0;
    for (let i = 0; i < before.length; i++) fields += fieldsOf(before[i]);
    if (raised) {
      seen.counted += 1;
      seen.values += argValues;
      seen.fields += fields;
    } else {
      const written = spend((b) => encode(result, b));
      if (written) {
        seen.counted += 1;
        seen.values += argValues + lastSpent;
        seen.fields += fields + fieldsOf(written);
      }
    }
  }
  if (!raised && reach && ReflectApply(SetSize, reach, []) > 0) {
    const back = spend((b) => {
      const found = new SetCtor();
      mutableParts(result, b, found);
      return found;
    });
    if (back) {
      ReflectApply(SetForEach, back, [(part) => {
        if (ReflectApply(SetHas, reach, [part])) ReflectApply(SetAdd, aliased, [id]);
      }]);
    }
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
      t[id] = {
        calls: seen.calls,
        written: seen.written,
        combos: [...seen.combos].map((c) => JSON.parse(c)),
        counted: seen.counted,
        values: seen.values,
        fields: seen.fields,
      };
    }
    const m = {};
    for (const [id, set] of Object.entries(mutated)) m[id] = [...set].sort();
    out = { types: t, mutated: m, aliased: [...aliased].sort(), stopped };
  } else if (mode === "capture") {
    const m = {};
    for (const [id, set] of Object.entries(mutated)) m[id] = [...set].sort();
    out = { calls, mutated: m, stopped };
  } else {
    out = judge;
  }
  writeFileSync(where, JSONStringify(out));
});
