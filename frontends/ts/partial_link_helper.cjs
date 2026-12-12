"use strict";
// ---- rustport partial conversion: linking code (docs/partial.md) ----
//
// Written by rustport into the copy's top folder as `__rustport_link.cjs`,
// beside `rustport.node` (the Rust extension); every linked module imports
// it first. The program may replace globals (`JSON`, `Map.prototype.set`)
// or declare its own `Object` or `Map` in a module: this file holds no
// program code, and takes every intrinsic it and the extension use once,
// when it loads (the first linked module's first import), before any
// linked function runs.

const ReflectApply = Reflect.apply;
const StringCtor = String;
const MapCtor = Map;
const MapGet = Map.prototype.get;
const MapSet = Map.prototype.set;
const ObjectGetOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
const ObjectFreeze = Object.freeze;

const IsProxy = require("node:util").types.isProxy;

const ext = require("./rustport.node");
ext.init(ObjectFreeze({
  ObjectPrototype: Object.prototype,
  ArrayPrototype: Array.prototype,
  MapPrototype: Map.prototype,
  Map: MapCtor,
  MapForEach: Map.prototype.forEach,
  MapSet,
  MapSize: ObjectGetOwnPropertyDescriptor(Map.prototype, "size").get,
  ObjectGetOwnPropertyDescriptor,
  IsProxy,
}));

// Set only when rustport watches (a case of `compare --partial`, the
// function comparison): then the calls that went back are counted and the
// core is judged on each.
const judge = globalThis[Symbol.for("rustport.judge")];
const registered = new MapCtor();

function count(table, key, why) {
  let per = table[key];
  if (per === undefined) {
    per = {};
    table[key] = per;
  }
  per[why] = (per[why] === undefined ? 0 : per[why]) + 1;
}

function thrownOf(error) {
  if (error !== null && (typeof error === "object" || typeof error === "function")) {
    try {
      return [StringCtor(error.name), StringCtor(error.message)];
    } catch {
      return ["<unreadable>", ""];
    }
  }
  return ["<not an Error>", ""];
}

// Any answer but a value ran the original function (the stub calls it
// itself): a value that did not cross ([2, reason]), an exception of the
// Rust code ([1, [name, message]]) or a panic ([3, message]). The original's
// own result or exception came out; of the Rust answer only the status,
// the reason and the exception's name and message are read.
//
// When rustport watches, this counts why and judges the core on this very
// call: an exception or a panic where the original returned, an exception
// of another name or message than the original's, or the binding's own
// failure ([2, "bind"]) is the core's failure. A value of another type
// ([2, "type"]) or a string with a lone surrogate ([2, "surrogate"]) never
// reached the core; a panic where the original threw stands for the
// exception the core could not make.
function back(key, answer, raised, error) {
  if (judge === undefined) return;
  const status = answer[0];
  const value = answer[1];
  const why = status === 2 ? value : status === 1 ? "exception" : "panic";
  count(judge.fallbacks, key, why);
  let failed;
  if (status === 2) {
    if (value === "bind") failed = "bind";
  } else if (!raised) {
    failed = why;
  } else if (status === 1) {
    const original = thrownOf(error);
    if (value[0] !== original[0]) failed = "exception-class";
    else if (value[1] !== original[1]) failed = "exception-message";
  }
  if (failed !== undefined) count(judge.core_failed, key, failed);
}

// The function comparison finds a chosen function (exported or not) and
// its original here; nothing else reads this table.
function register(key, linked, original) {
  ReflectApply(MapSet, registered, [key, { linked, original }]);
}

function lookup(key) {
  return ReflectApply(MapGet, registered, [key]);
}

module.exports = ObjectFreeze({ ext, back, register, lookup });
