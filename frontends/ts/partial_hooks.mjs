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
const aliasUnchecked = new Set(); // ids with a call that check could not finish
const MathMax = Math.max;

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

/** Whether `v` reaches one of `targets` (arrays, plain objects and Maps
 * it is or holds, values only, getters not run), stopping at the first. */
function reaches(v, targets, b, seen) {
  b[0] -= 1;
  if (b[0] < 0) throw new Unencodable("too large");
  if (v === null || typeof v !== "object" || ReflectApply(SetHas, seen, [v])) return false;
  if (ReflectApply(SetHas, targets, [v])) return true;
  ReflectApply(SetAdd, seen, [v]);
  const proto = ObjectGetPrototypeOf(v);
  if (ArrayIsArray(v) && proto === ArrayPrototype) {
    for (let i = 0; i < v.length; i++) {
      const d = ObjectGetOwnPropertyDescriptor(v, i);
      if (d !== undefined && "value" in d && reaches(d.value, targets, b, seen)) return true;
    }
  } else if (proto === MapPrototype) {
    let hit = false;
    ReflectApply(MapForEach, v, [(value, key) => {
      if (!hit) hit = reaches(key, targets, b, seen) || reaches(value, targets, b, seen);
    }]);
    return hit;
  } else if (proto === ObjectPrototype || proto === null) {
    for (const key of ReflectOwnKeys(v)) {
      const d = ObjectGetOwnPropertyDescriptor(v, key);
      if (d !== undefined && "value" in d && reaches(d.value, targets, b, seen)) return true;
    }
  }
  return false;
}

/** Whether `v` is no object (a primitive): it holds nothing a caller can
 * change, and what crosses for it needs no walk. */
const isPrimitive = (v) => v === null || (typeof v !== "object" && typeof v !== "function");

/** Whether every value of an array is a primitive (an index loop: the
 * program may have changed `Array.prototype`). */
function allPrimitive(vs) {
  for (let i = 0; i < vs.length; i++) if (!isPrimitive(vs[i])) return false;
  return true;
}

// The values the last `spend` walked; whether the last one that failed ran
// out of values (a call too large to write) rather than met a value that
// cannot cross (a class instance, a function, an accessor).
let lastSpent = 0;
let lastTooLarge = false;

/** The properties of the plain objects in a written value (each costs the
 * addon a descriptor read or a property set, more than an item) and the
 * UTF-16 units of its strings and property names (the addon transcodes
 * each string whole, issue #99, Momus's note 1). */
function extrasOf(e) {
  let fields = 0;
  let units = 0;
  const stack = [e];
  while (stack.length > 0) {
    const v = stack.pop();
    switch (v[0]) {
      case "string":
      case "utf16":
        units += v[1].length;
        break;
      case "array":
        for (const item of v[1]) stack.push(item);
        break;
      case "map":
        for (const [k, x] of v[1]) stack.push(k, x);
        break;
      case "object":
      case "nullobject":
        fields += v[1].length;
        for (const [k, x] of v[1]) {
          units += k.length;
          stack.push(x);
        }
        break;
      default:
        break;
    }
  }
  return [fields, units];
}

/** What primitives cross: [values, fields, units]. */
function primitiveCount(vs) {
  let units = 0;
  for (let i = 0; i < vs.length; i++) if (typeof vs[i] === "string") units += vs[i].length;
  return [vs.length, 0, units];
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
    if (e instanceof Unencodable) {
      lastTooLarge = per[0] < 0;
      // What it walked is spent too.
      budget[0] -= MAX_ITEMS - MathMax(per[0], 0);
      if (budget[0] < 0) stopped = true;
      return null;
    }
    throw e;
  }
}

/** What one side of a call (its arguments, or its result as a one-element
 * array) puts across the boundary, [values, fields, units], from what
 * `spend` wrote (`written`, the encoded values): a side too large to write
 * counts at least MAX_ITEMS values (issue #99: it counted nothing, so the
 * largest calls cost nothing); one the run's budget stopped is counted
 * only when it is primitives (no walk), else undefined (not known).
 * `skip`: a side that cannot cross at all (a class instance), not counted. */
function crossing(written, spent, tooLarge, values) {
  if (written !== null && written !== undefined) {
    let fields = 0;
    let units = 0;
    for (let i = 0; i < written.length; i++) {
      const [f, u] = extrasOf(written[i]);
      fields += f;
      units += u;
    }
    return [spent, fields, units];
  }
  if (written === null) return tooLarge ? [MAX_ITEMS, 0, 0] : "skip";
  return allPrimitive(values) ? primitiveCount(values) : undefined;
}

/** Calls `original` as the program called the watched function. */
function watch(id, original, self, args, names) {
  const before = spend((b) => {
    const out = [];
    for (let i = 0; i < args.length; i++) out.push(encode(args[i], b));
    return out;
  });
  const beforeSpent = lastSpent;
  const beforeTooLarge = lastTooLarge;
  if (mode === "observe") {
    const seen = types[id] ?? (types[id] = {
      calls: 0, written: 0, combos: new Set(), closed: false, counted: 0, values: 0, fields: 0, units: 0,
      uncounted: false,
    });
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
  // The values the call's arguments and result held, what the boundary
  // reads and makes (suggest's crossing cost), on each function's first
  // MAX_CALLS counted calls. A call whose values the run's budget left
  // unknown marks the function `uncounted` and ends its counting (issue
  // #99: such calls cost nothing, so the same function scored by where it
  // was called); suggest leaves it out only when no call was counted.
  const seen = mode === "observe" ? types[id] : undefined;
  if (seen !== undefined && !seen.uncounted && seen.counted < MAX_CALLS) {
    const into = crossing(before, beforeSpent, beforeTooLarge, args);
    let out = [0, 0, 0];
    if (!raised && into !== undefined && into !== "skip") {
      const written = spend((b) => [encode(result, b)]);
      out = crossing(written, lastSpent, lastTooLarge, [result]);
    }
    if (into === undefined || out === undefined) {
      seen.uncounted = true;
    } else if (into !== "skip" && out !== "skip") {
      seen.counted += 1;
      seen.values += into[0] + out[0];
      seen.fields += into[1] + out[1];
      seen.units += into[2] + out[2];
    }
  }
  // Whether the result is an object the arguments reach, on each
  // function's first MAX_CALLS calls until one is (Python's `aliased`,
  // issue #94): the result's arrays, plain objects and Maps first (mostly
  // few), then a walk of the arguments that stops at the first of them. A
  // primitive result or primitive arguments need no walk. A call whose
  // walk could not finish (too large, the run's budget spent) leaves the
  // function unchecked (issue #99, Python's issue #96: `firstLate` called
  // after the budget kept returning `rows[0]` as a candidate).
  if (mode === "observe" && !ReflectApply(SetHas, aliased, [id]) && (aliasChecked[id] ?? 0) < MAX_CALLS) {
    let checked = true;
    if (!raised && !isPrimitive(result) && !allPrimitive(args)) {
      const back = spend((b) => {
        const found = new SetCtor();
        mutableParts(result, b, found);
        return found;
      });
      if (back === null || back === undefined) {
        checked = false;
      } else if (ReflectApply(SetSize, back, []) > 0) {
        const hit = spend((b) => {
          const walked = new SetCtor();
          for (let i = 0; i < args.length; i++) if (reaches(args[i], back, b, walked)) return true;
          return false;
        });
        if (hit === null || hit === undefined) checked = false;
        else if (hit) ReflectApply(SetAdd, aliased, [id]);
      }
    }
    if (checked) aliasChecked[id] = (aliasChecked[id] ?? 0) + 1;
    else ReflectApply(SetAdd, aliasUnchecked, [id]);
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
        units: seen.units,
        uncounted: seen.uncounted,
      };
    }
    const m = {};
    for (const [id, set] of Object.entries(mutated)) m[id] = [...set].sort();
    out = {
      types: t,
      mutated: m,
      aliased: [...aliased].sort(),
      alias_unchecked: [...aliasUnchecked].filter((id) => !aliased.has(id)).sort(),
      stopped,
    };
  } else if (mode === "capture") {
    const m = {};
    for (const [id, set] of Object.entries(mutated)) m[id] = [...set].sort();
    out = { calls, mutated: m, stopped };
  } else {
    out = judge;
  }
  writeFileSync(where, JSONStringify(out));
});
