// rustport partial conversion: how JavaScript values are written down for
// the records and read back (docs/partial.md). Shared by partial_hooks.mjs
// (a case's run) and partial_calls.mjs (the function comparison).
//
// A value is written as a tagged list: ["number", "1.5"] (also "-0",
// "NaN", "Infinity", "-Infinity": exact for every number), ["string", s]
// (well formed) or ["utf16", [units]] (a string with a lone surrogate,
// which JSON cannot carry), ["boolean", b], ["null"], ["undefined"],
// ["array", [items]] with ["hole"] for a missing index, ["object",
// [[key, value], ...]] (a plain object, own keys in order; "nullobject"
// for one with a null prototype), ["map",
// [[key, value], ...]]. Anything else (a class instance, a function, an
// accessor property, a proxy-like exotic object) cannot be written.
//
// Every intrinsic used here is taken once, when this module loads (before
// the program runs), so a program that replaces `JSON.stringify` or
// `Array.isArray` changes nothing here.

const ObjectGetPrototypeOf = Object.getPrototypeOf;
const ObjectGetOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
const ReflectOwnKeys = Reflect.ownKeys;
const ReflectApply = Reflect.apply;
const ArrayIsArray = Array.isArray;
const ObjectIs = Object.is;
const ObjectCreate = Object.create;
const ObjectDefineProperty = Object.defineProperty;
const ObjectPrototype = Object.prototype;
const ArrayPrototype = Array.prototype;
const MapPrototype = Map.prototype;
const MapForEach = Map.prototype.forEach;
const MapSet = Map.prototype.set;
const MapSize = Object.getOwnPropertyDescriptor(Map.prototype, "size").get;
const StringIsWellFormed = String.prototype.isWellFormed;
const StringCharCodeAt = String.prototype.charCodeAt;
const StringFromCharCode = String.fromCharCode;
const NumberCtor = Number;
const StringCtor = String;
const MapCtor = Map;
const JSONStringify = JSON.stringify;
const ErrorCtor = Error;

export class Unencodable extends ErrorCtor {}

/** The values one record may walk before it stops writing (a list of n
 * items handed to n functions would otherwise be n²). */
export const MAX_ITEMS = 100000;

function numberText(v) {
  if (ObjectIs(v, -0)) return "-0";
  return StringCtor(v);
}

/** `v` written down; `budget` is a one-element array of values left. */
export function encode(v, budget) {
  budget[0] -= 1;
  if (budget[0] < 0) throw new Unencodable("too large");
  switch (typeof v) {
    case "number":
      return ["number", numberText(v)];
    case "string":
      if (ReflectApply(StringIsWellFormed, v, [])) return ["string", v];
      {
        const units = [];
        for (let i = 0; i < v.length; i++) units.push(ReflectApply(StringCharCodeAt, v, [i]));
        return ["utf16", units];
      }
    case "boolean":
      return ["boolean", v];
    case "undefined":
      return ["undefined"];
    case "object":
      break;
    default:
      throw new Unencodable(typeof v);
  }
  if (v === null) return ["null"];
  const proto = ObjectGetPrototypeOf(v);
  if (ArrayIsArray(v) && proto === ArrayPrototype) {
    const items = [];
    for (let i = 0; i < v.length; i++) {
      const d = ObjectGetOwnPropertyDescriptor(v, i);
      if (d === undefined) {
        items.push(["hole"]);
        budget[0] -= 1;
      } else if ("value" in d) {
        items.push(encode(d.value, budget));
      } else {
        throw new Unencodable("accessor");
      }
    }
    return ["array", items];
  }
  if (proto === MapPrototype) {
    ReflectApply(MapSize, v, []);
    const entries = [];
    ReflectApply(MapForEach, v, [(value, key) => {
      entries.push([encode(key, budget), encode(value, budget)]);
    }]);
    return ["map", entries];
  }
  if (proto === ObjectPrototype || proto === null) {
    const entries = [];
    for (const key of ReflectOwnKeys(v)) {
      if (typeof key !== "string") throw new Unencodable("symbol key");
      const d = ObjectGetOwnPropertyDescriptor(v, key);
      if (!("value" in d)) throw new Unencodable("accessor");
      if (!d.enumerable) throw new Unencodable("hidden property");
      entries.push([key, encode(d.value, budget)]);
    }
    // A null prototype is written apart: the core's objects have
    // `Object.prototype`, and `"toString" in o` tells them apart.
    return [proto === null ? "nullobject" : "object", entries];
  }
  throw new Unencodable("class instance");
}

/** A value made again from what `encode` wrote. */
export function decode(e) {
  switch (e[0]) {
    case "number":
      return e[1] === "-0" ? -0 : NumberCtor(e[1]);
    case "string":
      return e[1];
    case "utf16": {
      let s = "";
      for (const u of e[1]) s += StringFromCharCode(u);
      return s;
    }
    case "boolean":
      return e[1];
    case "null":
      return null;
    case "undefined":
      return undefined;
    case "array": {
      const out = [];
      out.length = e[1].length;
      e[1].forEach((item, i) => {
        if (item[0] !== "hole") out[i] = decode(item);
      });
      return out;
    }
    case "map": {
      const m = new MapCtor();
      for (const [k, v] of e[1]) ReflectApply(MapSet, m, [decode(k), decode(v)]);
      return m;
    }
    case "object":
    case "nullobject": {
      const o = e[0] === "object" ? {} : ObjectCreate(null);
      for (const [k, v] of e[1]) ObjectDefineProperty(o, k, { value: decode(v), writable: true, enumerable: true, configurable: true });
      return o;
    }
    default:
      throw new Unencodable(`unknown tag ${e[0]}`);
  }
}

/** One text per value, for comparing two written values. */
export function canonical(e) {
  return JSONStringify(e);
}

/** The shape of a value, as the boundary reads types (`suggest`'s
 * argument types): JSON text. `left` bounds the walk. */
export function shape(v, budget) {
  budget[0] -= 1;
  if (budget[0] < 0) throw new Unencodable("too large");
  switch (typeof v) {
    case "number":
      return "number";
    case "string":
      return ReflectApply(StringIsWellFormed, v, []) ? "string" : "string-lone";
    case "boolean":
      return "boolean";
    case "undefined":
      return "undefined";
    case "object":
      break;
    default:
      return ["other", typeof v];
  }
  if (v === null) return "null";
  const proto = ObjectGetPrototypeOf(v);
  const distinct = (list) => {
    const seen = new MapCtor();
    for (const s of list) {
      const key = JSONStringify(s);
      if (!seen.has(key)) seen.set(key, s);
      if (seen.size > 8) return "*";
    }
    return [...seen.keys()].sort().map((k) => seen.get(k));
  };
  if (ArrayIsArray(v) && proto === ArrayPrototype) {
    const items = [];
    for (let i = 0; i < v.length; i++) {
      const d = ObjectGetOwnPropertyDescriptor(v, i);
      if (d === undefined) return ["array-holes"];
      if (!("value" in d)) return ["other", "accessor"];
      items.push(shape(d.value, budget));
    }
    return ["array", distinct(items)];
  }
  if (proto === MapPrototype) {
    const keys = [];
    const values = [];
    ReflectApply(MapForEach, v, [(value, key) => {
      keys.push(shape(key, budget));
      values.push(shape(value, budget));
    }]);
    return ["map", distinct(keys), distinct(values)];
  }
  if (proto === ObjectPrototype || proto === null) {
    const fields = [];
    for (const key of ReflectOwnKeys(v)) {
      if (typeof key !== "string") return ["other", "symbol key"];
      const d = ObjectGetOwnPropertyDescriptor(v, key);
      if (!("value" in d) || !d.enumerable) return ["other", "accessor"];
      fields.push([key, shape(d.value, budget)]);
    }
    fields.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
    return ["object", fields];
  }
  return ["other", "class instance"];
}

/** A thrown value as the comparison reads it: its `name` and `message`. */
export function thrown(error) {
  if (error !== null && (typeof error === "object" || typeof error === "function")) {
    let name;
    let message;
    try {
      name = StringCtor(error.name);
      message = StringCtor(error.message);
    } catch {
      return ["<unreadable>", ""];
    }
    return [name, message];
  }
  return ["<not an Error>", typeof error === "string" ? error : typeof error];
}
