// rustport's static facts of a TypeScript project for `suggest` and
// `convert --partial` (docs/partial.md).
//
// usage: node partial_facts.mjs <source folder>
//
// Reads every .ts file under the folder with the TypeScript compiler (no
// project code runs) and prints one JSON document: `facts` in the shape
// `partial_facts.py` writes for Python (per function its place, size,
// parameters, the project functions it calls, the outside modules and
// globals it names, the module state it reads or changes, the parameters
// it changes in place, its shape), and `positions`, where V8 puts each
// function: `prof` is the line and column (0-based) of its parameter list,
// as `--cpu-prof` names a function, `cov` the offset coverage starts it
// at (the `function` keyword, an arrow's first token). Rust judges the
// facts (`src/partial/ts`); this file only reports them.
//
// Every lookup goes through the checker's symbols or tables built once per
// file, and a property chain is walked to its root only where it is
// written to (an assignment, a changing method's receiver), so 2000
// functions of one name, a chain of 2000 calls or 2000 times one pattern
// read in linear time (tests/partial_ts.rs). Exit codes: 0 written, 1
// syntax errors, 2 usage or I/O errors.

import "./node_version.mjs";
import { lstatSync, readdirSync } from "node:fs";
import path from "node:path";
import ts from "typescript";

/** Methods that change the array, map, set or object they are called on. */
const MUTATING_METHODS = new Set([
  "push", "pop", "shift", "unshift", "splice", "sort", "reverse", "fill", "copyWithin",
  "set", "delete", "clear", "add",
]);
/** Standard functions that change their first argument. */
const MUTATING_FUNCTIONS = new Set(["Object.assign", "Object.defineProperty", "Object.defineProperties",
  "Object.setPrototypeOf", "Reflect.set", "Reflect.defineProperty", "Reflect.deleteProperty", "Reflect.setPrototypeOf"]);
/** Methods whose answer depends on the locale. */
const LOCALE_METHODS = new Set(["localeCompare", "toLocaleString", "toLocaleUpperCase", "toLocaleLowerCase",
  "toLocaleDateString", "toLocaleTimeString"]);
/** Globals that read or write outside the program (a module's top-level use runs code at import). */
const IO_GLOBALS = new Set(["console", "process", "require", "fetch", "Buffer", "setTimeout", "setInterval",
  "setImmediate", "queueMicrotask", "__dirname", "__filename", "module", "exports", "XMLHttpRequest", "WebSocket"]);
/** Globals with a property worth naming (`Math.random`, `Date.now`). */
const QUALIFIED_GLOBALS = new Set(["Math", "Date", "performance", "crypto", "process", "console", "Object",
  "Reflect", "Intl", "JSON", "Atomics", "SharedArrayBuffer"]);

function fail(message, code = 2) {
  process.stderr.write(`partial_facts: ${message}\n`);
  process.exit(code);
}

const args = process.argv.slice(2);
if (args.length !== 1) fail("usage: node partial_facts.mjs <source folder>");
const root = path.resolve(args[0]);
let rootStat;
try {
  rootStat = lstatSync(root);
} catch (err) {
  fail(`cannot read ${args[0]}: ${err.code ?? err.message}`);
}
if (!rootStat.isDirectory()) fail(`not a folder: ${args[0]}`);

const errors = [];

/** Every .ts file under the folder, sorted, as "/"-separated relative paths. */
function listFiles(dir, prefix) {
  const files = [];
  for (const name of readdirSync(dir).sort()) {
    if (name.startsWith(".") || name === "node_modules") continue;
    const full = path.join(dir, name);
    const stat = lstatSync(full);
    const rel = prefix + name;
    if (stat.isSymbolicLink()) fail(`links are not supported: ${rel}`);
    if (stat.isDirectory()) files.push(...listFiles(full, rel + "/"));
    else if (name.endsWith(".ts") && !name.endsWith(".d.ts")) files.push(rel);
  }
  return files;
}

const files = listFiles(root, "");
const options = {
  target: ts.ScriptTarget.ES2022,
  module: ts.ModuleKind.ESNext,
  moduleResolution: ts.ModuleResolutionKind.Bundler,
  allowImportingTsExtensions: true,
  noEmit: true,
  strict: true,
  lib: ["lib.es2023.d.ts"],
  types: [],
  skipLibCheck: true,
};
// Only the source folder and the compiler's library folder are visible.
const libDir = path.dirname(ts.getDefaultLibFilePath(options));
const inside = (p, dir) => {
  const rel = path.relative(dir, path.resolve(p));
  return rel === "" || (!rel.startsWith("..") && !path.isAbsolute(rel));
};
const visible = (p) => inside(p, root) || inside(p, libDir);
const host = ts.createCompilerHost(options, true);
const baseHost = { ...host };
host.fileExists = (p) => visible(p) && baseHost.fileExists(p);
host.readFile = (p) => (visible(p) ? baseHost.readFile(p) : undefined);
host.directoryExists = (p) => visible(p) && (baseHost.directoryExists?.(p) ?? false);
host.getDirectories = (p) => (visible(p) ? (baseHost.getDirectories?.(p) ?? []) : []);
host.realpath = (p) => p;
const getSourceFile = host.getSourceFile;
host.getSourceFile = (p, ...rest) => (visible(p) ? getSourceFile(p, ...rest) : undefined);

const program = ts.createProgram(files.map((f) => path.join(root, f)), options, host);
const checker = program.getTypeChecker();
const syntax = program.getSyntacticDiagnostics();
if (syntax.length > 0) {
  for (const d of syntax) {
    const where = d.file ? `${relOf(d.file)}:${d.file.getLineAndCharacterOfPosition(d.start ?? 0).line + 1}: ` : "";
    process.stderr.write(`partial_facts: ${where}${ts.flattenDiagnosticMessageText(d.messageText, "\n")}\n`);
  }
  process.exit(1);
}

function relOf(sourceFile) {
  return path.relative(root, sourceFile.fileName).split(path.sep).join("/");
}

const isProjectFile = (sf) => sf !== undefined && !sf.isDeclarationFile && inside(sf.fileName, root);
const isLibFile = (sf) => sf !== undefined && inside(sf.fileName, libDir);
const hasModifier = (node, kind) => (ts.canHaveModifiers(node) ? ts.getModifiers(node) ?? [] : []).some((m) => m.kind === kind);
const lineOf = (sf, pos) => sf.getLineAndCharacterOfPosition(pos).line + 1;
const isFunctionLike = (n) => ts.isFunctionDeclaration(n) || ts.isFunctionExpression(n) || ts.isArrowFunction(n)
  || ts.isMethodDeclaration(n) || ts.isConstructorDeclaration(n) || ts.isGetAccessorDeclaration(n)
  || ts.isSetAccessorDeclaration(n);

// ------------------------------------------------------------ the declarations

/** What a project declaration is: by declaration node. */
const functionIds = new Map(); // declaration node -> function id
const classIds = new Map(); // class declaration -> "file:Name"
// Module-level variable declaration (or binding element) -> { id, mutable,
// opaque, init }. Every module-level binding is state (issue #94) but a
// constant primitive, a function and a global's alias: a call result, a
// regular expression or an alias of `console` hid state, output and
// randomness behind a name. `opaque`: what it holds is not a plain
// container, so calling it or a method through it (`log(..)`,
// `HAS_A.test(..)`, `store.bump()`) may change it; `init`: the expression
// whose globals its readers name (`const NOW = Date.now()`).
const stateIds = new Map();
const functions = []; // { id, node, sf, owner, name, arrow }

/** `e` without parentheses, `as`, `satisfies`, `<T>` and `!`. */
function bare(e) {
  while (e && (ts.isAsExpression(e) || ts.isSatisfiesExpression(e) || ts.isParenthesizedExpression(e)
    || ts.isTypeAssertionExpression(e) || ts.isNonNullExpression(e))) e = e.expression;
  return e;
}

/** The outermost expression that is only `n` behind parentheses, casts and
 * `!`: `bare` the other way round. */
function wrapped(n) {
  let e = n;
  while (ts.isParenthesizedExpression(e.parent) || ts.isNonNullExpression(e.parent) || ts.isAsExpression(e.parent)
    || ts.isSatisfiesExpression(e.parent) || ts.isTypeAssertionExpression(e.parent)) e = e.parent;
  return e;
}

const isAssignment = (n) => ts.isBinaryExpression(n) && n.operatorToken.kind >= ts.SyntaxKind.FirstAssignment
  && n.operatorToken.kind <= ts.SyntaxKind.LastAssignment;

// `assignedTo` of the expressions it passed: the members of one literal
// climb the literals around it once.
const assignedNodes = new Map();

/** Whether `n` is assigned to: the left of an assignment, the target of
 * `for .. of` or `for .. in`, or a target in an array or object pattern
 * there (`[Array.prototype.slice] = [fn]`, issue #124). */
function assignedTo(n) {
  const passed = [];
  let found;
  for (let e = wrapped(n); found === undefined; e = wrapped(e.parent)) {
    const p = e.parent;
    found = assignedNodes.get(e);
    passed.push(e);
    if (found !== undefined) break;
    if (isAssignment(p)) found = p.left === e;
    else if (ts.isForOfStatement(p) || ts.isForInStatement(p)) found = p.initializer === e;
    else if (!(ts.isArrayLiteralExpression(p) || ts.isObjectLiteralExpression(p) || ts.isSpreadElement(p)
      || ts.isSpreadAssignment(p) || (ts.isPropertyAssignment(p) && p.initializer === e))) found = false;
  }
  for (const e of passed) assignedNodes.set(e, found);
  return found;
}

/** Every name and member an assignment to `target` changes, with the
 * values it may get: `target` itself, or each target of an array or object
 * pattern (`[a[i], { n: b.n }] = ..`, issue #124). `each(written, slot,
 * whole)`: `slot.from` is the value (`whole`) or holds it, and so do the
 * `from` of `slot.up`, .. (a default in a pattern stands before what the
 * pattern is assigned). Defaults (`[x = 1]`) look like assignments of
 * their own: they are added to `defaults`. */
function assignedTargets(target, slot, whole, defaults, each) {
  const stack = [[target, slot, whole]];
  while (stack.length > 0) {
    const [written, at, all] = stack.pop();
    const e = bare(written);
    if (ts.isArrayLiteralExpression(e)) {
      for (const x of e.elements) {
        if (!ts.isOmittedExpression(x)) stack.push([ts.isSpreadElement(x) ? x.expression : x, at, false]);
      }
    } else if (ts.isObjectLiteralExpression(e)) {
      for (const x of e.properties) {
        if (ts.isPropertyAssignment(x)) stack.push([x.initializer, at, false]);
        else if (ts.isSpreadAssignment(x)) stack.push([x.expression, at, false]);
        else if (ts.isShorthandPropertyAssignment(x)) {
          const init = x.objectAssignmentInitializer;
          stack.push([x.name, init ? { from: init, up: at, taken: -1 } : at, init !== undefined]);
        }
      }
    } else if (e !== target && ts.isBinaryExpression(e) && e.operatorToken.kind === ts.SyntaxKind.EqualsToken) {
      defaults.add(e);
      stack.push([e.left, { from: e.right, up: at, taken: -1 }, true]);
    } else {
      each(written, at, all);
    }
  }
}

/** A number, string, template without substitutions, boolean, `null`,
 * `undefined` or signed number: a constant of it is no state. */
function isPrimitiveLiteral(init) {
  const e = bare(init);
  if (!e) return false;
  if (ts.isNumericLiteral(e) || ts.isBigIntLiteral(e) || ts.isStringLiteral(e) || ts.isNoSubstitutionTemplateLiteral(e)) return true;
  if (e.kind === ts.SyntaxKind.TrueKeyword || e.kind === ts.SyntaxKind.FalseKeyword || e.kind === ts.SyntaxKind.NullKeyword) return true;
  if (ts.isIdentifier(e) && e.text === "undefined") return kindOf(e).kind === "global";
  return ts.isPrefixUnaryExpression(e) && (e.operator === ts.SyntaxKind.MinusToken || e.operator === ts.SyntaxKind.PlusToken)
    && (ts.isNumericLiteral(bare(e.operand)) || ts.isBigIntLiteral(bare(e.operand)));
}

/** Whether what `init` makes may change or run code it holds: anything but
 * a primitive or a regular expression without the `g` or `y` flag (only
 * those keep `lastIndex` between calls). What a function does with an
 * opaque binding is judged by `useWrites` (issue #99); a read-only table
 * stays a read. Not by the checker's type: asking it for the type of
 * module bindings walks the module's control flow, n times n for n
 * bindings. */
function isOpaque(init) {
  const e = bare(init);
  if (e && ts.isRegularExpressionLiteral(e)) return /\/[a-z]*[gy][a-z]*$/.test(e.text);
  if (e && (ts.isNewExpression(e) || ts.isCallExpression(e)) && ts.isIdentifier(e.expression)
    && e.expression.text === "RegExp" && kindOf(e.expression).kind === "global") {
    const flags = e.arguments?.[1];
    if (flags === undefined) return false;
    const text = bare(flags);
    return !(ts.isStringLiteral(text) || ts.isNoSubstitutionTemplateLiteral(text)) || /[gy]/.test(text.text);
  }
  return !isPrimitiveLiteral(e) && !makesPrimitive(e);
}

const PRIMITIVE_OPERATORS = new Set([
  ts.SyntaxKind.PlusToken, ts.SyntaxKind.MinusToken, ts.SyntaxKind.AsteriskToken, ts.SyntaxKind.SlashToken,
  ts.SyntaxKind.PercentToken, ts.SyntaxKind.AsteriskAsteriskToken, ts.SyntaxKind.LessThanLessThanToken,
  ts.SyntaxKind.GreaterThanGreaterThanToken, ts.SyntaxKind.GreaterThanGreaterThanGreaterThanToken,
  ts.SyntaxKind.AmpersandToken, ts.SyntaxKind.BarToken, ts.SyntaxKind.CaretToken, ts.SyntaxKind.LessThanToken,
  ts.SyntaxKind.GreaterThanToken, ts.SyntaxKind.LessThanEqualsToken, ts.SyntaxKind.GreaterThanEqualsToken,
  ts.SyntaxKind.EqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsToken, ts.SyntaxKind.EqualsEqualsEqualsToken,
  ts.SyntaxKind.ExclamationEqualsEqualsToken, ts.SyntaxKind.InKeyword, ts.SyntaxKind.InstanceOfKeyword,
]);

/** Globals whose call makes a primitive whatever the arguments are. */
const PRIMITIVE_CALLS = new Set(["Date.now", "Number", "String", "Boolean", "parseInt", "parseFloat",
  "Number.parseInt", "Number.parseFloat", "Number.isInteger", "Number.isFinite", "Number.isNaN", "isNaN", "isFinite",
  "encodeURIComponent", "decodeURIComponent", "encodeURI", "decodeURI", "BigInt", "String.fromCharCode",
  "String.fromCodePoint"]);
/** String methods whose result is not a primitive. */
const NON_PRIMITIVE_STRING_METHODS = new Set(["split", "match", "matchAll"]);

/** An expression whose value is a primitive whatever its operands are
 * (`2 * Math.PI`, `` `${a}-${b}` ``, `typeof x`, `!x`, `Date.now()`,
 * `Math.max(..)`, `"-".repeat(20)`): nothing runs when it is read later
 * (issue #99). */
function makesPrimitive(e) {
  if (!e) return false;
  if (ts.isBinaryExpression(e)) return PRIMITIVE_OPERATORS.has(e.operatorToken.kind);
  if (ts.isCallExpression(e)) {
    const name = globalCallee(e.expression);
    if (PRIMITIVE_CALLS.has(name) || name.startsWith("Math.")) return true;
    // A string method called on a string written out.
    const callee = bare(e.expression);
    if (!ts.isPropertyAccessExpression(callee) || NON_PRIMITIVE_STRING_METHODS.has(callee.name.text)) return false;
    const receiver = bare(callee.expression);
    return (ts.isStringLiteral(receiver) || ts.isNoSubstitutionTemplateLiteral(receiver)
      || ts.isTemplateExpression(receiver)) && containerMethod(callee);
  }
  return ts.isPrefixUnaryExpression(e) || ts.isTypeOfExpression(e) || ts.isVoidExpression(e)
    || ts.isTemplateExpression(e);
}

/** The `Name.member` of a callee that is a global (`Object.keys`), or "". */
function globalCallee(callee) {
  const c = bare(callee);
  if (ts.isIdentifier(c)) return kindOf(c).kind === "global" ? c.text : "";
  if (ts.isPropertyAccessExpression(c) && ts.isIdentifier(c.expression) && kindOf(c.expression).kind === "global") {
    return `${c.expression.text}.${c.name.text}`;
  }
  return "";
}

// ------------------------------------------------------------ value classes
//
// What a module binding holds, from its initializer (issue #99): PRIM is a
// primitive (a binding of one is no opaque state); DATA holds no code at
// all (array and object literals of primitives, `JSON.parse(..)`, a
// standard Map or Set of them); PLAIN holds no accessor but may hold
// functions or regular expressions; CODE: reading a property of it may run
// code (a getter, a setter, `valueOf`, `toString`, `toJSON`, a computed
// member such as `[Symbol.iterator]`, `__proto__`, a project class's
// instance, `Object.create`, a proxy) or it is not known (a call of the
// outside world). A project function's call has the class of what it
// returns.
const PRIM = 0;
const DATA = 1;
const PLAIN = 2;
const CODE = 3;
const SPECIAL_MEMBERS = new Set(["valueOf", "toString", "toJSON", "toLocaleString", "__proto__", "constructor"]);
/** Globals whose result has the class of their arguments. */
const KEEPING_CALLS = new Set(["Object.freeze", "Object.values", "Object.entries", "Object.fromEntries",
  "structuredClone", "Array.of"]);
/** Globals whose result is strings or primitives. */
const DATA_RESULT_CALLS = new Set(["JSON.parse", "Object.keys", "Object.getOwnPropertyNames"]);
/** Standard constructors whose instances run no project code when read
 * and hold what they are given. */
const DATA_CLASSES = new Set(["Map", "Set", "Array", "Date", "WeakMap", "WeakSet", "URLSearchParams"]);
/** Standard functions that read a DATA argument without changing it. */
const READING_CALLS = new Set(["Object.keys", "Object.values", "Object.entries", "Object.hasOwn",
  "Object.getOwnPropertyNames", "Array.isArray", "JSON.stringify", "structuredClone"]);
/** Of those, the ones whose result holds the argument's parts. */
const VALUES_CALLS = new Set(["Object.values", "Object.entries"]);
/** Standard container methods that call a function argument with parts of
 * the receiver. */
const CALLBACK_METHODS = new Set(["map", "forEach", "filter", "find", "findIndex", "findLast", "findLastIndex",
  "some", "every", "reduce", "reduceRight", "flatMap", "sort", "toSorted"]);
/** Of those, the ones whose result holds what the callback returns. */
const RESULT_FROM_CALLBACK = new Set(["map", "flatMap", "reduce", "reduceRight"]);
const returnClassMemo = new Map();
/** An `env` key: the function's locals are followed (see classOfInner). */
const LOCALS_FOLLOWED = Symbol("locals followed");
const isConstDeclaration = (d) => ts.isVariableDeclarationList(d.parent)
  && (d.parent.flags & ts.NodeFlags.Const) !== 0;

/** The class of what `init` makes; `env` maps a callback's parameter
 * declarations to the class of the receiver's parts. Without the checker's
 * types: see `isOpaque`. */
function classOf(init, env) {
  const e = bare(init);
  if (!env && e && classMemo.has(e)) return classMemo.get(e);
  let c;
  try {
    c = classOfInner(e, env);
  } catch (err) {
    // A literal nested thousands deep or a long chain of calls ran the
    // recursion out of stack: not known.
    if (err instanceof RangeError) return CODE;
    throw err;
  }
  // Not before every module binding has its class: one read earlier is
  // CODE until then.
  if (!env && e && classesKnown) classMemo.set(e, c);
  return c;
}
const classMemo = new Map();
let classesKnown = false;

function classOfInner(e, env) {
  if (!e) return CODE;
  if (isPrimitiveLiteral(e) || makesPrimitive(e)) return PRIM;
  if (ts.isRegularExpressionLiteral(e) || isFunctionLike(e)) return PLAIN;
  const most = (items, f) => items.reduce((c, x) => (c === CODE ? c : Math.max(c, f(x))), DATA);
  if (ts.isArrayLiteralExpression(e)) {
    return most(e.elements, (x) => classOf(ts.isSpreadElement(x) ? x.expression : x, env));
  }
  if (ts.isObjectLiteralExpression(e)) {
    return most(e.properties, (p) => {
      if (ts.isSpreadAssignment(p)) return classOf(p.expression, env);
      if (!p.name || ts.isComputedPropertyName(p.name) || ts.isGetAccessorDeclaration(p)
        || ts.isSetAccessorDeclaration(p)) return CODE;
      if ((ts.isIdentifier(p.name) || ts.isStringLiteral(p.name)) && SPECIAL_MEMBERS.has(p.name.text)) return CODE;
      if (ts.isMethodDeclaration(p)) return PLAIN;
      if (ts.isShorthandPropertyAssignment(p)) return classOf(p.name, env);
      return ts.isPropertyAssignment(p) ? classOf(p.initializer, env) : CODE;
    });
  }
  if (ts.isConditionalExpression(e)) return Math.max(classOf(e.whenTrue, env), classOf(e.whenFalse, env));
  if (ts.isBinaryExpression(e)) {
    const op = e.operatorToken.kind;
    if (op === ts.SyntaxKind.BarBarToken || op === ts.SyntaxKind.QuestionQuestionToken
      || op === ts.SyntaxKind.AmpersandAmpersandToken) return Math.max(classOf(e.left, env), classOf(e.right, env));
    return CODE;
  }
  if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
    // An enum's member is a number or a string (`Edge.Left` in a table
    // handed to a call: PR #100 review round 1, yoga's EDGE_MAP).
    if (ts.isIdentifier(bare(e.expression))) {
      const symbol = resolved(bare(e.expression));
      const decl = symbol?.valueDeclaration ?? symbol?.declarations?.[0];
      if (decl && ts.isEnumDeclaration(decl)) return PRIM;
    }
    // A member written out of the object literal it is made of (`Edge.All`
    // with `const Edge = { All: 8 } as const`, the same table): that
    // member's class.
    const key = keyOf(e);
    const made = key !== undefined ? madeOf(e.expression) : undefined;
    if (made && ts.isObjectLiteralExpression(made) && !literalInfo(made).spread) {
      const members = literalInfo(made).byName.get(String(key)) ?? [];
      if (members.length === 1 && ts.isPropertyAssignment(members[0])) return classOf(members[0].initializer, env);
    }
    // A part of a value holds no more than the value; a global's member
    // (`Math.PI` is an alias, not here) is not known.
    return classOf(e.expression, env);
  }
  if (ts.isIdentifier(e)) {
    const symbol = resolved(e);
    const decl = symbol?.valueDeclaration ?? symbol?.declarations?.[0];
    if (env && decl && env.has(decl)) return env.get(decl);
    // An enum: its members are numbers and strings.
    if (decl && ts.isEnumDeclaration(decl)) return DATA;
    if (e.text === "undefined" || e.text === "NaN" || e.text === "Infinity") {
      if (kindOf(e).kind === "global") return PRIM;
    }
    const k = kindOf(e);
    if (k.kind === "state") return stateClass(k.decl);
    if (k.kind === "function") return PLAIN;
    // A constant primitive (not state).
    if (k.kind === "local" && ts.isVariableDeclaration(k.decl) && isConstDeclaration(k.decl)
      && isPrimitiveLiteral(k.decl.initializer)) return PRIM;
    // In a callback whose parameters are followed (`useWrites`): a local or
    // parameter of the function holds a part only when it was handed one,
    // and then its own uses are judged.
    if (env?.get(LOCALS_FOLLOWED) && (k.kind === "local" || k.kind === "param")) return DATA;
    return CODE;
  }
  const callee = ts.isCallExpression(e) || ts.isNewExpression(e) ? bare(e.expression) : undefined;
  const container = callee !== undefined && ts.isCallExpression(e) && ts.isPropertyAccessExpression(callee)
    && containerMethod(callee);
  // In a followed callback (see LOCALS_FOLLOWED), what a call or `new`
  // makes holds a part only through its arguments: a part it reaches
  // otherwise is a use of that binding or held name, judged there.
  if (callee !== undefined && !container && env?.get(LOCALS_FOLLOWED)) {
    return most(e.arguments ?? [], (a) => classOf(ts.isSpreadElement(a) ? a.expression : a, env));
  }
  if (ts.isNewExpression(e)) {
    const name = globalCallee(e.expression);
    if (name === "RegExp") return PLAIN;
    return DATA_CLASSES.has(name) ? most(e.arguments ?? [], (a) => classOf(a, env)) : CODE;
  }
  if (!ts.isCallExpression(e)) return CODE;
  const name = globalCallee(e.expression);
  if (name === "RegExp") return PLAIN;
  if (DATA_RESULT_CALLS.has(name)) return DATA;
  if (KEEPING_CALLS.has(name)) return most(e.arguments, (a) => classOf(a, env));
  if (name === "Array.from") return e.arguments.length === 1 ? classOf(e.arguments[0], env) : CODE;
  if (ts.isIdentifier(callee) && kindOf(callee).kind === "function") return returnClass(functionNode(callee));
  if (container) {
    // `ROWS.map((r) => [r.name, r])`: the receiver's parts, what the
    // callbacks make of them, and the other arguments.
    const receiver = classOf(callee.expression, env);
    if (receiver === CODE) return CODE;
    if (PRIMITIVE_METHODS.has(callee.name.text)) return PRIM;
    const fromCallback = RESULT_FROM_CALLBACK.has(callee.name.text);
    return Math.max(receiver, most(e.arguments, (a) => {
      const f = bare(a);
      if (!isFunctionLike(f)) return classOf(f, env);
      if (!fromCallback) return DATA;
      const inner = new Map(env ?? []);
      for (const p of f.parameters) {
        if (ts.isIdentifier(p.name)) inner.set(p, receiver);
        else for (const b of bindingNames(p.name)) inner.set(b, receiver);
      }
      return returnClassOf(f, inner);
    }));
  }
  return CODE;
}

/** The function-like node a project function's name declares. */
function functionNode(identifier) {
  const symbol = resolved(identifier);
  const decl = symbol?.valueDeclaration ?? symbol?.declarations?.[0];
  if (!decl) return undefined;
  if (isFunctionLike(decl)) return decl;
  return ts.isVariableDeclaration(decl) && isFunctionLike(bare(decl.initializer)) ? bare(decl.initializer) : undefined;
}

/** The class of what a project function returns, once per function. */
function returnClass(fn) {
  if (!fn) return CODE;
  if (returnClassMemo.has(fn)) return returnClassMemo.get(fn);
  // A function returning its own call (directly or through others) is
  // not known while it is being worked out.
  returnClassMemo.set(fn, CODE);
  const c = returnClassOf(fn, undefined);
  returnClassMemo.set(fn, c);
  return c;
}

/** The class of what `fn` returns: its returns, not those of the
 * functions inside it. A promise or a generator is not known. */
function returnClassOf(fn, env) {
  if (hasModifier(fn, ts.SyntaxKind.AsyncKeyword) || fn.asteriskToken !== undefined) return CODE;
  if (!fn.body) return CODE;
  if (!ts.isBlock(fn.body)) return classOf(fn.body, env);
  let c = PRIM; // `undefined` without a return
  const walk = (n) => {
    if (c === CODE || isFunctionLike(n) || ts.isClassDeclaration(n) || ts.isClassExpression(n)) return;
    if (ts.isReturnStatement(n)) {
      if (n.expression) c = Math.max(c, classOf(n.expression, env));
      return;
    }
    ts.forEachChild(n, walk);
  };
  ts.forEachChild(fn.body, walk);
  return c;
}

// Functions and classes first: a binding's kind may name them.
const moduleBindings = [];
for (const sf of program.getSourceFiles()) {
  if (!isProjectFile(sf)) continue;
  const file = relOf(sf);
  for (const statement of sf.statements) {
    if (ts.isFunctionDeclaration(statement) && statement.name && statement.body) {
      const id = `${file}:${statement.name.text}`;
      functionIds.set(statement, id);
      functions.push({ id, node: statement, sf, owner: null, name: statement.name.text, arrow: false });
    } else if (ts.isVariableStatement(statement)) {
      const isConst = (statement.declarationList.flags & ts.NodeFlags.Const) !== 0;
      for (const d of statement.declarationList.declarations) {
        const init = d.initializer;
        if (ts.isIdentifier(d.name) && isConst && init && (ts.isArrowFunction(init) || ts.isFunctionExpression(init))) {
          const id = `${file}:${d.name.text}`;
          functionIds.set(d, id);
          functionIds.set(init, id);
          functions.push({ id, node: init, sf, owner: null, name: d.name.text, arrow: true, declaration: d });
        } else {
          moduleBindings.push({ file, d, isConst });
        }
      }
    } else if (ts.isClassDeclaration(statement) && statement.name) {
      const className = statement.name.text;
      classIds.set(statement, `${file}:${className}`);
      for (const member of statement.members) {
        if ((ts.isMethodDeclaration(member) || ts.isGetAccessorDeclaration(member) || ts.isSetAccessorDeclaration(member))
          && member.body && member.name && (ts.isIdentifier(member.name) || ts.isPrivateIdentifier(member.name))) {
          const name = member.name.text.replace(/^#/, "");
          const id = `${file}:${className}.${name}`;
          if (!functionIds.has(member)) {
            functionIds.set(member, id);
            functions.push({ id, node: member, sf, owner: className, name, arrow: false });
          }
        }
      }
    }
  }
}

function bindingNames(pattern) {
  const out = [];
  const walk = (p) => {
    for (const e of p.elements) {
      if (ts.isOmittedExpression(e)) continue;
      if (ts.isIdentifier(e.name)) out.push(e);
      else walk(e.name);
    }
  };
  walk(pattern);
  return out;
}

// ------------------------------------------------------------ resolving names

/** The symbol at an identifier. The name in `{ rows }` is a property and a
 * use of the variable `rows` at once, and the checker gives the property
 * there: the variable is the one that is read (`{ rows: rows }`), or
 * written where the literal is a pattern (`({ rows } = o)`). */
function symbolAt(identifier) {
  const p = identifier.parent;
  return p && ts.isShorthandPropertyAssignment(p) && p.name === identifier
    ? checker.getShorthandAssignmentValueSymbol(p)
    : checker.getSymbolAtLocation(identifier);
}

/** The symbol an identifier stands for, imports followed to what they name. */
function resolved(identifier) {
  let symbol = symbolAt(identifier);
  if (symbol && symbol.flags & ts.SymbolFlags.Alias) {
    try {
      symbol = checker.getAliasedSymbol(symbol);
    } catch {
      return undefined;
    }
  }
  return symbol;
}

/** An outside module's name as the facts give it: `fs` for `fs/promises`,
 * `@scope/name` for a scoped package. `bare`: without `node:`. */
function moduleName(bare) {
  const parts = bare.split("/");
  return bare.startsWith("@") ? parts.slice(0, 2).join("/") : parts[0];
}

/** The outside module the name of an import (`symbol`, an alias) comes
 * from (`fs` for `node:fs`), or undefined. */
function importedModule(symbol) {
  const importOf = (d) => {
    while (d && !ts.isImportDeclaration(d) && !ts.isImportEqualsDeclaration(d)) d = d.parent;
    return d;
  };
  // Not only the first: a type of the same name may stand before the import.
  const decl = symbol.declarations?.map(importOf).find((d) => d !== undefined);
  if (!decl) return undefined;
  const spec = ts.isImportDeclaration(decl) ? decl.moduleSpecifier
    : ts.isExternalModuleReference(decl.moduleReference) ? decl.moduleReference.expression : undefined;
  if (!spec || !ts.isStringLiteral(spec) || spec.text.startsWith(".")) return undefined;
  return moduleName(spec.text.replace(/^node:/, ""));
}

// What a core can write of the modules outside the project (issue #353):
// these members of `node:path`, for which the runtime has a function
// (`js::path_join`) or states the value (`path.sep`) and which a partial
// core may name. `path.posix` is `path` there. `path.resolve` and
// `path.relative` read the folder the process runs in, which a core may
// not, and nothing of any other module is in a core's reach. Two things
// are judged by it, both where a name would otherwise go unseen: a module
// binding's initializer (`directInit`) and a name another file of the
// project passes on (`passedOn`). A function that names an outside module
// itself is left out whatever it names of it, as before. A test holds the
// list against the runtime and the names the crate check refuses
// (tests/partial_ts.rs).
const CORE_PATH_MODULES = new Set(["path", "path/posix"]);
const CORE_PATH_MEMBERS = new Set(["join", "normalize", "isAbsolute", "dirname", "basename", "extname", "parse", "format",
  "sep", "delimiter"]);
/** How many imports and re-exports a name is followed through. */
const MAX_PASSED_ON = 8;

/** The module an import or re-export names, a string literal, for the
 * declaration of an alias in it; else undefined. */
function specifierOf(d) {
  let n = d;
  while (n && !ts.isImportDeclaration(n) && !ts.isExportDeclaration(n) && !ts.isImportEqualsDeclaration(n)) n = n.parent;
  if (!n) return undefined;
  const spec = ts.isImportEqualsDeclaration(n)
    ? (ts.isExternalModuleReference(n.moduleReference) ? n.moduleReference.expression : undefined)
    : n.moduleSpecifier;
  return spec && ts.isStringLiteral(spec) ? spec : undefined;
}

/** The modules outside the project a name may be from (`specs`, without
 * `node:`), as one list every such name shares: whether a core can write
 * a member of one of them (`core`), and what a use of the name is (`use`:
 * the modules as the facts give them, in order, each once). Made once and
 * never changed: a list of its own for each name a file passes on took the
 * memory of names times modules, and sorting it at each use the time
 * (issue #314, the security review of PR #361). */
function outsideList(specs) {
  return {
    specs,
    core: specs.some((spec) => CORE_PATH_MODULES.has(spec)),
    use: { kind: "external", names: [...new Set(specs.map(moduleName))].sort() },
  };
}

/** The outside modules a function or an initializer names: `singles`, the
 * names one at a time, and `lists`, the lists of more than one module (an
 * `outsideList`'s `use.names`) as they are. A list named n times is kept
 * once and never copied (issue #314: a thousand names, each of a thousand
 * modules passed on whole, held a million). */
function addOutside(names, singles, lists) {
  if (names.length > 1) lists.add(names);
  else for (const m of names) singles.add(m);
}

/** The names of `singles` and of every list of `lists`, in order, each
 * once. A list that is all there is is given itself, not a copy: the
 * functions that name only it share it. */
function mergedNames(singles, lists) {
  if (lists.size === 1 && singles.size === 0) return lists.values().next().value;
  const all = new Set(singles);
  for (const list of lists) for (const m of list) all.add(m);
  return [...all].sort();
}

/** The list of one outside module, once per module. */
const oneOutsideMemo = new Map();
function oneOutside(spec) {
  let list = oneOutsideMemo.get(spec);
  if (!list) oneOutsideMemo.set(spec, (list = outsideList([spec])));
  return list;
}

/** The outside modules a file of the project passes on whole (`export *
 * from "node:url"`): its own and those of the files of the project it
 * passes on whole. Once per file. */
const starsMemo = new Map();
function outsideStars(sf) {
  const known = starsMemo.get(sf);
  if (known) return known;
  const found = new Set();
  const seen = new Set();
  const todo = [sf];
  while (todo.length > 0) {
    const file = todo.pop();
    if (seen.has(file)) continue;
    seen.add(file);
    for (const s of file.statements) {
      if (!ts.isExportDeclaration(s) || s.exportClause || s.isTypeOnly || !s.moduleSpecifier
        || !ts.isStringLiteral(s.moduleSpecifier)) continue;
      if (!s.moduleSpecifier.text.startsWith(".")) {
        found.add(s.moduleSpecifier.text.replace(/^node:/, ""));
        continue;
      }
      const next = checker.getSymbolAtLocation(s.moduleSpecifier)?.declarations?.find((d) => ts.isSourceFile(d));
      if (next && isProjectFile(next)) todo.push(next);
    }
  }
  const list = outsideList([...found].sort());
  starsMemo.set(sf, list);
  return list;
}

/** The name `name` as only an outside module `file` passes on whole can
 * give it: of one of those modules; which one is not known, so it is a
 * name of each. Undefined when the file passes none on. */
function starOrigin(file, name) {
  const list = outsideStars(file);
  return list.specs.length > 0 ? { list, name } : undefined;
}

/** Where the name of an import or re-export (`symbol`, an alias) is from
 * when that is outside the project: `{ list, name }`, the modules it may
 * be of and its name there (`*` for the module itself), through the files
 * of the project that pass it on (`export { readFileSync } from
 * "node:fs"`, an import exported again, `export * as`; issue #353), or as
 * `starOrigin` says. Undefined for a name of the project. Once per symbol. */
const originMemo = new Map();
function outsideOrigin(symbol) {
  if (originMemo.has(symbol)) return originMemo.get(symbol);
  const found = originOf(symbol);
  originMemo.set(symbol, found);
  return found;
}

function originOf(symbol) {
  // The file of the project the last step asks for the name, and the name.
  let asked;
  let s = symbol;
  for (let i = 0; s !== undefined && i < MAX_PASSED_ON; i++) {
    asked = undefined;
    // Not only the first: a type of the same name may stand before the import.
    for (const d of s.declarations ?? []) {
      const spec = specifierOf(d);
      if (spec === undefined) continue;
      const own = ts.isImportSpecifier(d) || ts.isExportSpecifier(d) ? (d.propertyName ?? d.name).text : "default";
      // Node's modules are their own default export.
      const name = own === "default" ? "*" : own;
      if (!spec.text.startsWith(".")) return { list: oneOutside(spec.text.replace(/^node:/, "")), name };
      asked = { spec, name };
      break;
    }
    if (!(s.flags & ts.SymbolFlags.Alias)) return undefined;
    try {
      s = checker.getImmediateAliasedSymbol(s);
    } catch {
      return undefined;
    }
  }
  // The file has no such name of its own: an outside module it passes on
  // whole may (a default export is not passed on that way).
  if (s === undefined && asked !== undefined && asked.name !== "*") {
    const file = checker.getSymbolAtLocation(asked.spec)?.declarations?.find((d) => ts.isSourceFile(d));
    if (file && isProjectFile(file)) return starOrigin(file, asked.name);
  }
  return undefined;
}

/** Whether `e`, standing for `node:path` or its `posix`, is only taken
 * apart there, inside a function, into members a core can write: `const {
 * join, sep: s } = path` (issue #314: a function that did so was a use of
 * the whole module). Not a pattern inside the pattern (`{ posix: { join }
 * }`), the rest (`...others`), a computed key or an assignment (`({ join }
 * = path)`): those stay a use of the module. Nor a pattern at module
 * level: a request shows the function that calls `put(a, "x")`, not the
 * `const { join: put } = path` above it, so what `put` is would be a guess
 * of the model's. */
function takenApart(e) {
  const whole = wrapped(e);
  const d = whole.parent;
  return ts.isVariableDeclaration(d) && d.initializer === whole && ts.isObjectBindingPattern(d.name)
    && ts.findAncestor(d, isFunctionLike) !== undefined
    && d.name.elements.every((element) => {
      const key = element.propertyName ?? element.name;
      return !element.dotDotDotToken && ts.isIdentifier(element.name) && (ts.isIdentifier(key) || ts.isStringLiteral(key))
        && CORE_PATH_MEMBERS.has(key.text);
    });
}

/** Whether a core can write what `node` is used for, `node` being a name
 * from outside as `origin` says: a member of `node:path` in the list
 * above, named itself, read of the module (`path.join`, `path.posix.join`)
 * or taken out of it (`takenApart`). The module used any other way is not:
 * held under another name (`const p = path`), handed on. */
function coreCanWrite(node, origin) {
  if (!origin.list.core) return false;
  let at = node;
  let member = origin.name;
  while (member === "*" || member === "posix") {
    const read = namespaceRead(at);
    if (!read) return takenApart(at);
    at = read.node;
    member = read.name;
  }
  return CORE_PATH_MEMBERS.has(member);
}

/** What a name that files of the project pass on from outside is where
 * `node` uses it (issue #353): a use of the modules it may be from. Or
 * undefined: a name of the project, or one a core can write (`join` of
 * `node:path`), which stays what it was before, a global of that name. */
function passedOn(symbol, node) {
  if (!symbol || !(symbol.flags & ts.SymbolFlags.Alias)) return undefined;
  const origin = outsideOrigin(symbol);
  return origin === undefined || coreCanWrite(node, origin) ? undefined : origin.list.use;
}

/** What an identifier in an expression refers to. `external`: the outside
 * modules (`names`) it is from, one unless only an `export *` gives it. */
function kindOf(identifier) {
  const symbol = symbolAt(identifier);
  if (symbol && symbol.flags & ts.SymbolFlags.Alias) {
    const outside = importedModule(symbol);
    // A module's name is a specifier of it: the list of that one module.
    if (outside !== undefined) return oneOutside(outside).use;
    const passed = passedOn(symbol, identifier);
    if (passed !== undefined) return passed;
  }
  return symbolKind(resolved(identifier), identifier.text);
}

/** What a symbol (`text`: the name it was reached by) refers to. A project
 * module's namespace (`import * as o`) is `namespace` (issue #99). */
function symbolKind(symbol, text) {
  const decl = symbol?.valueDeclaration ?? symbol?.declarations?.[0];
  if (!decl) return { kind: "global", name: text };
  const sf = decl.getSourceFile();
  if (!isProjectFile(sf)) return { kind: "global", name: text };
  if (ts.isSourceFile(decl)) return { kind: "namespace", symbol, file: relOf(sf) };
  if (functionIds.has(decl)) return { kind: "function", id: functionIds.get(decl) };
  if (classIds.has(decl)) return { kind: "class", id: classIds.get(decl) };
  if (stateIds.has(decl)) return { kind: "state", decl, ...stateIds.get(decl) };
  if (ts.isParameter(decl)) return { kind: "param", decl };
  // An export no kind above names (issue #99, Argus on PR #100's second
  // review): `export default <expression>` (an arrow, a function
  // expression, an object literal) and an anonymous default function or
  // class. What it runs or changes is not followed, so a use of it is a
  // use of its whole module (below `use`), as a namespace handed on.
  if (ts.isExportAssignment(decl)
    || ((ts.isFunctionDeclaration(decl) || ts.isClassDeclaration(decl)) && !decl.name)) {
    return { kind: "unknown", symbol: checker.getSymbolAtLocation(sf) ?? sf.symbol, file: relOf(sf) };
  }
  const alias = aliasOf(decl);
  if (alias !== undefined) return { kind: "alias", name: alias };
  return { kind: "local", decl };
}

// A project module's namespace (`import * as o from "./other.ts"`, issue
// #99, Argus on PR #100): `o.name` and `o["name"]` are uses of that
// export, as if it were imported by name; any other use of `o` (handed on,
// a computed key, spread) may reach every export. Its exports by name,
// once per module.
const exportsMemo = new Map();
const ownExportsMemo = new Map();
function exportsOf(moduleSymbol) {
  let byName = exportsMemo.get(moduleSymbol);
  if (byName) return byName;
  byName = new Map();
  const own = new Map();
  let list = [];
  try {
    list = checker.getExportsOfModule(moduleSymbol);
  } catch (err) {
    if (!(err instanceof RangeError)) throw err;
  }
  for (const s of list) {
    let target = s;
    if (s.flags & ts.SymbolFlags.Alias) {
      try {
        target = checker.getAliasedSymbol(s);
      } catch {
        target = undefined;
      }
    }
    byName.set(s.name, target);
    own.set(s.name, s);
  }
  exportsMemo.set(moduleSymbol, byName);
  ownExportsMemo.set(moduleSymbol, own);
  return byName;
}

/** A project module's export `name` as the module declares it: an alias
 * where it passes the name on (`export { x } from "./other.ts"`), not what
 * that stands for; undefined without such an export. */
function exportOf(moduleSymbol, name) {
  exportsOf(moduleSymbol);
  return ownExportsMemo.get(moduleSymbol).get(name);
}

/** The member read `o.name` or `o["name"]` a namespace identifier starts
 * (through parentheses and type assertions), as { node, name }, or
 * undefined for any other use. */
function namespaceRead(n) {
  let e = n;
  for (;;) {
    const p = e.parent;
    if ((ts.isParenthesizedExpression(p) || ts.isNonNullExpression(p) || ts.isAsExpression(p)
      || ts.isSatisfiesExpression(p) || ts.isTypeAssertionExpression(p)) && p.expression === e) {
      e = p;
      continue;
    }
    if (ts.isPropertyAccessExpression(p) && p.expression === e) return { node: p, name: p.name.text };
    if (ts.isElementAccessExpression(p) && p.expression === e) {
      const k = bare(p.argumentExpression);
      if (ts.isStringLiteral(k) || ts.isNoSubstitutionTemplateLiteral(k)) return { node: p, name: k.text };
    }
    return undefined;
  }
}

// The modules some function uses as a whole namespace.
const wholesale = new Set();

/** The opaque module bindings a namespace used as a whole reaches: its
 * exports, through re-exports and namespaces it exports. */
function wholesaleStates(changed) {
  const seen = new Set();
  const todo = [...wholesale];
  while (todo.length > 0) {
    const m = todo.pop();
    if (seen.has(m)) continue;
    seen.add(m);
    for (const [name, target] of exportsOf(m)) {
      if (target === undefined) continue;
      const k = symbolKind(target, name);
      if (k.kind === "state" && k.opaque) changed.add(k.id);
      else if (k.kind === "namespace") todo.push(k.symbol);
    }
  }
}

/** The expressions `fn` hands back: its returns, not those of the functions
 * inside it. */
function returnedExpressions(fn) {
  if (!fn.body) return [];
  if (!ts.isBlock(fn.body)) return [fn.body];
  const found = [];
  const walk = (n) => {
    if (isFunctionLike(n) || ts.isClassDeclaration(n) || ts.isClassExpression(n)) return;
    if (ts.isReturnStatement(n) && n.expression) found.push(n.expression);
    else ts.forEachChild(n, walk);
  };
  ts.forEachChild(fn.body, walk);
  return found;
}

/** What `source` (an initializer, or a function for what it hands back)
 * makes part of its value: module bindings by id, and as nodes the project
 * functions it calls for a part and the initializers whose parts it takes.
 * It follows what `classOf` does: a literal's members, a member read,
 * either side of an operator, the arguments a standard function or
 * constructor keeps, what a container method hands on of its receiver, and
 * what a callback returns (`map`). A callback may return what it is handed,
 * the elements of the receiver: of a constant those its initializer names,
 * not the constant (`ROWS.push(..)` leaves `ROWS.map((r) => r)` alone),
 * unless it is handed the receiver as well (`handedWhole`). */
function heldValues(source) {
  const held = new Set();
  const stack = isFunctionLike(source) ? returnedExpressions(source) : [source];
  let elementsOf; // the receiver on the top of the stack, asked for its elements
  while (stack.length > 0) {
    let e = stack.pop();
    const elements = e === elementsOf;
    elementsOf = undefined;
    if (ts.isSpreadElement(e)) e = e.expression;
    e = bare(e);
    if (!e || isPrimitiveLiteral(e) || makesPrimitive(e)) continue;
    if (ts.isIdentifier(e)) {
      const k = kindOf(e);
      if (k.kind === "state") held.add(elements && k.init && !k.mutable ? k.init : k.id);
    } else if (ts.isObjectLiteralExpression(e)) {
      for (const p of e.properties) {
        if (ts.isShorthandPropertyAssignment(p)) stack.push(p.name);
        else if (ts.isPropertyAssignment(p)) stack.push(p.initializer);
        else if (ts.isSpreadAssignment(p)) stack.push(p.expression);
      }
    } else if (ts.isArrayLiteralExpression(e)) {
      for (const x of e.elements) stack.push(x);
    } else if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
      stack.push(e.expression);
    } else if (ts.isConditionalExpression(e)) {
      stack.push(e.whenTrue, e.whenFalse);
    } else if (ts.isBinaryExpression(e)) {
      stack.push(e.left, e.right);
    } else if (ts.isNewExpression(e)) {
      for (const a of e.arguments ?? []) stack.push(a);
    } else if (ts.isCallExpression(e)) {
      const callee = bare(e.expression);
      const name = globalCallee(callee);
      const called = (f) => {
        const fn = ts.isIdentifier(f) && kindOf(f).kind === "function" ? functionNode(f) : undefined;
        if (fn) held.add(fn);
        return fn;
      };
      if (name === "structuredClone") continue; // shares nothing with its argument
      if (KEEPING_CALLS.has(name) || name === "Array.from") {
        for (const a of e.arguments) stack.push(a);
      } else if (!called(callee) && containerMethod(callee) && !PRIMITIVE_METHODS.has(callee.name.text)) {
        const returned = RESULT_FROM_CALLBACK.has(callee.name.text);
        let whole = false;
        for (const a of e.arguments) {
          const f = bare(a);
          const fn = isFunctionLike(f) ? f : returned ? called(f) : undefined;
          if (!fn) stack.push(a);
          if (!fn || !returned) continue;
          if (fn === f) for (const r of returnedExpressions(f)) stack.push(r);
          whole ||= handedWhole(fn, callee.name.text);
        }
        stack.push(callee.expression);
        if (!whole && (returned || elements)) elementsOf = callee.expression;
      }
    }
  }
  return held;
}

/** Whether the callback `fn` of `method` (`map`, `reduce`) takes its last
 * argument, the array it runs over. */
function handedWhole(fn, method) {
  const before = method.startsWith("reduce") ? 3 : 2;
  return fn.parameters.length > before || fn.parameters.some((p) => p.dotDotDotToken);
}

/** Whether a binding that starts with `init`, no type written on it, stays
 * a primitive: `init` is written as one (`0`, `"a"`, `n + 1`, `String(x)`,
 * an enum's member, a constant of one, either of two). `null` and
 * `undefined` are none, and an assertion, a call or another binding may
 * give it a wider type (`0 as number | number[]`, PR #132's fourth
 * reviews). Not by the checker: see `changedHolders`. */
function writtenPrimitive(init) {
  const written = (e) => {
    while (e && ts.isParenthesizedExpression(e)) e = e.expression;
    return e;
  };
  const stack = [init];
  while (stack.length > 0) {
    let e = written(stack.pop());
    if (e && ts.isConditionalExpression(e)) {
      stack.push(e.whenTrue, e.whenFalse);
      continue;
    }
    if (e && ts.isPropertyAccessExpression(e) && ts.isIdentifier(e.expression)
      && resolved(e.expression)?.declarations?.some(ts.isEnumDeclaration)
      && (symbolAt(e.name)?.flags & ts.SymbolFlags.EnumMember) !== 0) continue;
    if (e && ts.isIdentifier(e)) {
      const k = kindOf(e);
      if (k.kind === "global" && (e.text === "NaN" || e.text === "Infinity")) continue;
      if (k.kind !== "local" || k.decl.type) return false;
      e = written(k.decl.initializer);
    }
    if (!e || e !== bare(e) || e.kind === ts.SyntaxKind.NullKeyword || ts.isVoidExpression(e)
      || ts.isIdentifier(e) || !(isPrimitiveLiteral(e) || makesPrimitive(e))) return false;
  }
  return true;
}

/** Adds the bindings that hold one of `changed` (`const API = { cache }`
 * where `cache.push(1)` runs), at any distance: what is read through them
 * changes too (PR #132's security review). A binding of a primitive is
 * copied where it is named, not held (`let on = false; const O = { on }`):
 * by the type written on it, asked for only where it changes and is held,
 * or by what it starts with. `let c = null` may hold a table later, and
 * the checker infers a type not written out from the assignments before
 * it, n of them for each of n tables. Each
 * initializer and function is read once and marks what it makes once,
 * however many names one pattern declares and however many changed bindings
 * it holds. */
function changedHolders(changed) {
  const madeBy = new Map(); // initializer -> the bindings it makes
  const primitives = new Map(); // bindings that start as a primitive
  for (const [decl, s] of stateIds) {
    if (s.cls === PRIM) primitives.set(s.id, decl);
    if (!s.opaque || !s.init) continue;
    if (!madeBy.has(s.init)) madeBy.set(s.init, []);
    madeBy.get(s.init).push(s.id);
  }
  const heldIn = new Map(); // binding, function or initializer -> what holds it
  const sources = new Set(madeBy.keys());
  for (const source of sources) {
    for (const value of heldValues(source)) {
      if (!heldIn.has(value)) heldIn.set(value, []);
      heldIn.get(value).push(source);
      if (typeof value !== "string") sources.add(value);
    }
  }
  const todo = [...changed];
  while (todo.length > 0) {
    const value = todo.pop();
    if (!heldIn.has(value)) continue;
    const decl = primitives.get(value);
    if (decl && (decl.type ? primitiveTyped(decl.name) : writtenPrimitive(stateIds.get(decl).init))) continue;
    for (const source of heldIn.get(value)) {
      if (!sources.delete(source)) continue;
      todo.push(source);
      for (const id of madeBy.get(source) ?? []) {
        if (changed.has(id)) continue;
        changed.add(id);
        todo.push(id);
      }
    }
  }
}

// A variable that holds a global (`const out = console`, `const m = Math`,
// `const { random } = Math`, `let say = console.log`), at any level, as
// the global's name (`console`, `Math.random`): its uses name that global
// (issue #94). By declaration, once each; a declaration is resolved before
// one naming it in the usual order, so a chain of n aliases is n steps.
const aliasMemo = new Map();
const MAX_ALIAS_DEPTH = 64;
let aliasDepth = 0;

function aliasOf(decl) {
  if (aliasMemo.has(decl)) return aliasMemo.get(decl);
  if (aliasDepth >= MAX_ALIAS_DEPTH) return undefined;
  aliasMemo.set(decl, undefined);
  aliasDepth += 1;
  let name;
  try {
    if (ts.isVariableDeclaration(decl) && ts.isIdentifier(decl.name) && decl.initializer) {
      name = aliasText(decl.initializer);
    } else if (ts.isBindingElement(decl) && ts.isIdentifier(decl.name) && !decl.dotDotDotToken
      && ts.isObjectBindingPattern(decl.parent) && ts.isVariableDeclaration(decl.parent.parent)
      && decl.parent.parent.initializer) {
      const base = aliasText(decl.parent.parent.initializer);
      const key = decl.propertyName ?? decl.name;
      if (base !== undefined && !base.includes(".") && (ts.isIdentifier(key) || ts.isStringLiteral(key))) {
        name = `${base}.${key.text}`;
      }
    }
  } finally {
    aliasDepth -= 1;
  }
  aliasMemo.set(decl, name);
  return name;
}

/** The global an expression is (`console`, `Math.random`, an alias of
 * one), else undefined. */
function aliasText(init) {
  const e = bare(init);
  if (!e) return undefined;
  if (ts.isIdentifier(e)) {
    const k = kindOf(e);
    return k.kind === "global" ? e.text : k.kind === "alias" ? k.name : undefined;
  }
  if (ts.isPropertyAccessExpression(e)) {
    const base = aliasText(e.expression);
    if (base === undefined) return undefined;
    return base.includes(".") ? base : `${base}.${e.name.text}`;
  }
  return undefined;
}

/** What a module binding's initializer names that its readers name with
 * it: the globals, as a function names them (`Date`, `Date.now`), and the
 * modules outside the project of which it uses what a core cannot write
 * (`external`; issue #353: `const home = homedir()` was a constant of the
 * core, which has no `homedir`), with those of the bindings it reads. Not
 * inside a function it holds: that runs only when called, and calling
 * through such a binding (opaque by its type) counts as changing it. One
 * called where it is written (`(() => homedir())()`) runs with the
 * initializer and is read (issue #314). What a function of the project it
 * calls names is not: `suggest` follows the calls of functions, not of
 * initializers. Once per declaration. */
const initNamesMemo = new Map();
const directInitMemo = new Map();
const membersOfAnyKey = new Map(); // type -> what `x[k]` may read from it

/** Whether a function expression is called where it is written. */
function calledInPlace(fn) {
  const callee = wrapped(fn);
  return ts.isCallExpression(callee.parent) && callee.parent.expression === callee;
}

/** The globals and outside modules `decl`'s initializer names itself
 * (`external` and `lists`: see `addOutside`) and the module bindings it
 * reads, once per declaration. */
function directInit(decl) {
  let info = directInitMemo.get(decl);
  if (info) return info;
  info = { globals: new Set(), external: new Set(), lists: new Set(), deps: [] };
  directInitMemo.set(decl, info);
  const outside = (names) => addOutside(names, info.external, info.lists);
  // A use of the global `name` where `at` stands: of its member as well
  // (`Date.now`).
  const global = (name, at) => {
    info.globals.add(name);
    const p = at.parent;
    if (!name.includes(".") && ts.isPropertyAccessExpression(p) && p.expression === at) info.globals.add(`${name}.${p.name.text}`);
  };
  // `o.name`, `o` being a file of the project (issue #314: such a read was
  // not followed, so `paths.root` and `handed.homedir()` named nothing
  // where `root` and `homedir`, imported by name, named `os`): the binding
  // of that name, as if it were imported by name; a global the file has
  // under that name (`export const { random } = Math`); a name the file
  // passes on from outside; or, the file having no such name, one only an
  // outside module it passes on whole can give.
  const member = (symbol, read) => {
    const exports = exportsOf(symbol);
    const target = exports.get(read.name);
    if (target === undefined) {
      if (exports.has(read.name)) return;
      const file = symbol.declarations?.find((d) => ts.isSourceFile(d));
      const origin = file ? starOrigin(file, read.name) : undefined;
      if (origin !== undefined && !coreCanWrite(read.node, origin)) outside(origin.list.use.names);
      return;
    }
    const passed = passedOn(exportOf(symbol, read.name), read.node);
    if (passed !== undefined) {
      outside(passed.names);
      return;
    }
    const k = symbolKind(target, read.name);
    if (k.kind === "state" && k.decl !== decl) {
      info.deps.push(k.decl);
    } else if (k.kind === "alias") {
      global(k.name, read.node);
    } else if (k.kind === "namespace") {
      // `export * as inner from "./paths.ts"`, read as `mid.inner.root`.
      const inner = namespaceRead(read.node);
      if (inner) member(k.symbol, inner);
    }
  };
  const walk = (n) => {
    if (ts.isIdentifier(n)) {
      if (isNameOnly(n) || isTypePosition(n)) return;
      const k = kindOf(n);
      if (k.kind === "global" || k.kind === "alias") {
        global(k.kind === "global" ? n.text : k.name, n);
      } else if (k.kind === "state" && k.decl !== decl) {
        info.deps.push(k.decl);
      } else if (k.kind === "external") {
        // `join("data", "names.txt")` of `node:path` is the core's to
        // write; `homedir()`, `readFileSync(..)` and `resolve(..)` are not.
        const origin = outsideOrigin(symbolAt(n));
        if (origin === undefined || !coreCanWrite(n, origin)) outside(k.names);
      } else if (k.kind === "namespace") {
        const read = namespaceRead(n);
        if (read) member(k.symbol, read);
      }
      return;
    }
    if (ts.isTypeNode(n) && !ts.isExpressionWithTypeArguments(n)) return;
    if (ts.isClassExpression(n) || (isFunctionLike(n) && !calledInPlace(n))) return;
    ts.forEachChild(n, walk);
  };
  const init = stateIds.get(decl)?.init;
  if (init) walk(init);
  return info;
}

function initNames(decl) {
  const known = initNamesMemo.get(decl);
  if (known) return known;
  // Without recursion: a chain of n bindings, each reading the next one
  // declared after it, is n deep.
  const stack = [[decl, false]];
  const open = new Set();
  while (stack.length > 0) {
    const [d, done] = stack.pop();
    if (initNamesMemo.has(d)) continue;
    const info = directInit(d);
    if (!done) {
      open.add(d);
      stack.push([d, true]);
      for (const dep of info.deps) if (!initNamesMemo.has(dep) && !open.has(dep)) stack.push([dep, false]);
      continue;
    }
    const found = { globals: new Set(info.globals), external: new Set(info.external), lists: new Set(info.lists) };
    for (const dep of info.deps) {
      const read = initNamesMemo.get(dep);
      if (!read) continue;
      for (const g of read.globals) found.globals.add(g);
      for (const m of read.external) found.external.add(m);
      for (const list of read.lists) found.lists.add(list);
    }
    initNamesMemo.set(d, found);
  }
  return initNamesMemo.get(decl);
}

const CONTAINER_INTERFACES = new Set(["Array", "ReadonlyArray", "Map", "ReadonlyMap", "Set", "ReadonlySet", "String",
  "Object"]);

/** Whether `callee` (`x.get`, `table.hasOwnProperty`) is a method the
 * standard library declares on Array, Map, Set, String or Object: an own
 * method of the value (`{ toString() {..} }`) is declared in the project. */
function containerMethod(callee) {
  if (!ts.isPropertyAccessExpression(callee)) return false;
  let decl;
  try {
    decl = checker.getSymbolAtLocation(callee.name)?.declarations?.[0];
  } catch (err) {
    // The checker resolves the receiver's type through the bindings it
    // names, recursively: a chain of 1000 constants each naming the next
    // one declared after it ran it out of stack. Not known: a change.
    if (err instanceof RangeError) return false;
    throw err;
  }
  if (!decl || isProjectFile(decl.getSourceFile())) return false;
  if (patchedMethods.has("*") || patchedMethods.has(callee.name.text)) return false;
  const owner = decl.parent;
  return owner !== undefined && ts.isInterfaceDeclaration(owner) && CONTAINER_INTERFACES.has(owner.name.text);
}

// Standard prototypes the project changes (issue #99, Argus on PR #100):
// once `Map.prototype.get` is replaced, calling `.get` runs project code.
// Anywhere in the project, `Array.prototype.x = ..` (any assignment,
// `++`, `delete`) changes `x`; `Array.prototype` used any other way
// (`Object.defineProperty(Map.prototype, ..)`, handed to a function,
// bound to a name) may change any method, `*`, except reading one of its
// members (`Array.prototype.push.call(..)`). One walk of every file, before
// any value's class or function's facts.
const patchedMethods = new Set();
const PROTOTYPE_OWNERS = new Set(["Array", "Map", "Set", "String", "Object"]);
// Those of them changed on `Array.prototype` itself: an array's copy
// methods are its own members, so no use of another prototype replaces
// one (PR #109's first review, Momus's item 1: `p === Object.prototype`
// in one file turned every `a.slice()` of the project into no copy).
const patchedArrayMethods = new Set();
// The same walk collects where a project class may replace an array copy
// method (issue #107, Argus's note 1 on PR #105's second review): a class
// with an `extends` clause and the members it declares (a computed name,
// such as `static get [Symbol.species]` that `slice`, `map` and `filter`
// build their result with, may be any of them: `*`), and any other
// prototype changed as above (`Shared.prototype.slice = ..`). Judged on
// first use, by `copyOverridden`.
const copyOverrideCandidates = [];
for (const sf of program.getSourceFiles()) {
  if (!isProjectFile(sf)) continue;
  // An explicit stack: a literal nested thousands deep is no recursion.
  const stack = [sf];
  while (stack.length > 0) {
    const n = stack.pop();
    ts.forEachChild(n, (c) => {
      stack.push(c);
    });
    if (ts.isClassLike(n) && n.heritageClauses?.some((h) => h.token === ts.SyntaxKind.ExtendsKeyword)) {
      const keys = [];
      for (const m of n.members) {
        if (!m.name || ts.isPrivateIdentifier(m.name)) continue;
        if (ts.isComputedPropertyName(m.name)) keys.push("*");
        else if (!m.modifiers?.some((x) => x.kind === ts.SyntaxKind.StaticKeyword)) keys.push(m.name.text);
      }
      if (keys.length > 0) copyOverrideCandidates.push([n, keys]);
    }
    // `X.prototype` and `X["prototype"]`, the owner behind a cast too
    // (`(Array as any).prototype.slice = ..`, PR #109's first review,
    // Argus's item 2).
    if ((ts.isPropertyAccessExpression(n) || ts.isElementAccessExpression(n)) && keyOf(n) === "prototype") {
      const owner = bare(n.expression);
      const standard = ts.isIdentifier(owner) && PROTOTYPE_OWNERS.has(owner.text);
      const patched = (key) => {
        if (standard) {
          patchedMethods.add(key);
          if (owner.text === "Array") patchedArrayMethods.add(key);
        } else {
          copyOverrideCandidates.push([n, [key]]);
        }
      };
      const e = wrapped(n);
      const p = e.parent;
      if ((ts.isPropertyAccessExpression(p) || ts.isElementAccessExpression(p)) && p.expression === e) {
        // The member itself may be behind a cast where it is assigned
        // (`(Array.prototype.slice as unknown) = ..`) and in a pattern
        // (issue #124).
        const q = wrapped(p).parent;
        const assigned = assignedTo(p) || ts.isDeleteExpression(q)
          || ((ts.isPrefixUnaryExpression(q) || ts.isPostfixUnaryExpression(q))
            && (q.operator === ts.SyntaxKind.PlusPlusToken || q.operator === ts.SyntaxKind.MinusMinusToken));
        if (assigned) {
          const key = keyOf(p);
          patched(typeof key === "string" ? key : "*");
        }
      } else {
        patched(definedKey(e) ?? "*");
      }
    }
  }
}

let overriddenCopies;
const arrayLike = (type) => (type.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown)) === 0
  && checker.isArrayLikeType(type);

/** Whether a project class whose instances are arrays may replace the
 * array method `name` (`copyOverrideCandidates`): such an instance may be
 * handed where an array is declared (`function f(a: Row[])`), so its
 * `slice` is no copy there either. Worked out once, on first use. */
function copyOverridden(name) {
  if (!overriddenCopies) {
    overriddenCopies = new Set();
    for (const [node, keys] of copyOverrideCandidates) {
      const wanted = keys.filter((k) => (k === "*" || NEW_ARRAY_METHODS.has(k)) && !overriddenCopies.has(k));
      if (wanted.length > 0 && arrayInstances(node)) for (const k of wanted) overriddenCopies.add(k);
    }
  }
  return overriddenCopies.has("*") || overriddenCopies.has(name);
}

/** Whether the checker types the instances of a class (by its `extends`
 * clause) or a prototype (`X.prototype`) as arrays: `any` says nothing
 * (a function's `prototype`) unless it comes from a cast of the owner
 * (`(Shared as any).prototype`), where what the owner constructs without
 * the cast decides; a checker out of stack says yes. */
function arrayInstances(node) {
  try {
    let type;
    if (ts.isClassLike(node)) {
      const base = node.heritageClauses.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword)?.types[0];
      if (!base) return false;
      type = checker.getTypeAtLocation(base);
    } else {
      type = checker.getTypeAtLocation(node);
      if (type.flags & ts.TypeFlags.Any) {
        return checker.getTypeAtLocation(bare(node.expression)).getConstructSignatures()
          .some((made) => arrayLike(made.getReturnType()));
      }
    }
    return arrayLike(type);
  } catch (err) {
    if (err instanceof RangeError) return true;
    throw err;
  }
}

/** Whether the project may replace the array method `name` (issue #107):
 * on `Array.prototype` (`patchedArrayMethods`; another standard prototype
 * is not an array's), or in a class of its own extending `Array`
 * (`copyOverridden`). */
function replacedArrayMethod(name) {
  return patchedArrayMethods.has("*") || patchedArrayMethods.has(name) || copyOverridden(name);
}

/** The member a call that is known to change one member of what it is
 * handed changes, the prototype `e` being that: `Object.defineProperty`
 * and `Reflect.defineProperty` with a literal key, and `spyOn` of a module
 * outside the project or a global (`vi.spyOn(String.prototype, "repeat")`
 * in a test, PR #100 review round 1: as `*` it made every standard method
 * of ui-tui a write). Any other call may change any member: undefined. */
function definedKey(e) {
  const p = e.parent;
  if (!ts.isCallExpression(p) || p.arguments.length < 2 || p.arguments[0] !== e) return undefined;
  const key = bare(p.arguments[1]);
  if (!ts.isStringLiteral(key) && !ts.isNoSubstitutionTemplateLiteral(key)) return undefined;
  const callee = bare(p.expression);
  const name = globalCallee(callee);
  if (name === "Object.defineProperty" || name === "Reflect.defineProperty") return key.text;
  if (ts.isPropertyAccessExpression(callee) && callee.name.text === "spyOn" && ts.isIdentifier(callee.expression)) {
    const k = kindOf(callee.expression).kind;
    if (k === "external" || k === "global") return key.text;
  }
  return undefined;
}

// ------------------------------------------------------------ opaque bindings
//
// Issue #99 (Argus's review of PR #98): what a function does with an
// opaque module binding is a write unless it is one of two reads:
//
// - a standard container method called through it (`NAMES.map(f)`,
//   `BY_NAME.get(k)`); on one that holds functions (not DATA), what the
//   method hands out is followed (`COMMANDS.find(..).run()` calls through
//   it) and a method calling a function argument with its parts
//   (`FNS.forEach(..)`) is a write unless the argument is a function
//   written there, whose parameters are followed;
// - a property read whose result is not called (`TABLE[k]`, `LIMITS.max`)
//   on a binding that is not CODE (no read runs code through it).
//
// Everything else may run code it holds or let it out to code that does: a
// call through it, handing it to a call (`[x].forEach(log)`,
// `Array.prototype.push.call(ARR, x)`), binding it to a name
// (`const f = nextId`, `const { bump } = store`), a comma or `?:` result,
// a spread, arithmetic or a template (`valueOf`, `toString`), returning
// it. Only testing it (`if (X)`, `!X`, `X === y`, `typeof X`) reads it. A
// DATA one may also be iterated, handed to a reading standard function
// (`Object.keys(TABLE)`), spread into a global's call (`Math.max(...XS)`),
// used with an operator or the right of `in`. What a read hands to a local
// (`const h = handlers.onItem`, `const row = ROWS.get(k)`, a `for .. of`
// variable, a callback's parameter) is followed: calling it or handing
// it to a method that calls it is a write, and so is changing it
// (`row.n += 1`, `row.items.push(x)`).

function isCallee(e) {
  const p = e.parent;
  return ((ts.isCallExpression(p) || ts.isNewExpression(p)) && p.expression === e)
    || (ts.isTaggedTemplateExpression(p) && p.tag === e);
}

/** Whether `e`'s value is only tested: a condition, `!`, `typeof`,
 * `void`, `===`/`!==` (no conversion), the left of `&&`, or the left of
 * `||`/`??` that is itself only tested. */
function onlyTested(e) {
  const p = e.parent;
  if (!p) return false;
  if ((ts.isIfStatement(p) || ts.isWhileStatement(p) || ts.isDoStatement(p)) && p.expression === e) return true;
  if ((ts.isForStatement(p) || ts.isConditionalExpression(p)) && p.condition === e) return true;
  if (ts.isPrefixUnaryExpression(p) && p.operator === ts.SyntaxKind.ExclamationToken) return true;
  if (ts.isTypeOfExpression(p) || ts.isVoidExpression(p)) return true;
  if (ts.isBinaryExpression(p)) {
    const op = p.operatorToken.kind;
    if (op === ts.SyntaxKind.EqualsEqualsEqualsToken || op === ts.SyntaxKind.ExclamationEqualsEqualsToken) return true;
    if (p.left !== e) return false;
    if (op === ts.SyntaxKind.AmpersandAmpersandToken) return true;
    if (op === ts.SyntaxKind.BarBarToken || op === ts.SyntaxKind.QuestionQuestionToken) return onlyTested(p);
  }
  return false;
}

/** Whether `e`'s value only meets an operator or a key: `a + X`,
 * `` `${X}` ``, `T[X]`, `-X`, `switch (X)`. On a value that is not CODE
 * none of them runs project code. */
function harmless(e) {
  const p = e.parent;
  if (!p) return false;
  if (ts.isBinaryExpression(p)) {
    return PRIMITIVE_OPERATORS.has(p.operatorToken.kind)
      && !(p.operatorToken.kind === ts.SyntaxKind.InstanceOfKeyword && p.right === e);
  }
  if (ts.isTemplateSpan(p) && p.expression === e) return true;
  if (ts.isElementAccessExpression(p) && p.argumentExpression === e) return true;
  if (ts.isPrefixUnaryExpression(p)) {
    return p.operator !== ts.SyntaxKind.PlusPlusToken && p.operator !== ts.SyntaxKind.MinusMinusToken;
  }
  return (ts.isSwitchStatement(p) || ts.isCaseClause(p)) && p.expression === e;
}

// A part of a module binding: the initializer expressions it is (`nodes`,
// at most MAX_PARTS, `null` for a primitive) when they are known, else
// only the class it is at most (`cls`).
const MAX_PARTS = 64;
/** Container methods whose result is a part of the receiver. */
const ELEMENT_METHODS = new Set(["find", "findLast", "at", "get", "pop", "shift"]);
/** Container methods whose result is a primitive. */
const PRIMITIVE_METHODS = new Set(["includes", "indexOf", "lastIndexOf", "has", "join", "some", "every",
  "findIndex", "findLastIndex", "startsWith", "endsWith", "charAt", "charCodeAt", "codePointAt", "localeCompare",
  "toUpperCase", "toLowerCase", "trim", "trimStart", "trimEnd", "padStart", "padEnd", "repeat", "toFixed"]);

/** The expression a value is made of: `Object.freeze(x)` is `x`, a module
 * binding is its initializer (a binding changed anywhere makes its readers
 * read changing state, so its initializer is what a candidate sees). */
function madeOf(e, depth = 0) {
  const x = bare(e);
  if (!x || depth > 16) return undefined;
  if (ts.isCallExpression(x) && x.arguments.length === 1 && globalCallee(x.expression) === "Object.freeze") {
    return madeOf(x.arguments[0], depth + 1);
  }
  if (ts.isIdentifier(x)) {
    const k = kindOf(x);
    if (k.kind !== "state" || k.redefined || !ts.isVariableDeclaration(k.decl)) return undefined;
    return k.decl.initializer ? madeOf(k.decl.initializer, depth + 1) : undefined;
  }
  return x;
}

const partOf = (nodes, cls) => ({ nodes, cls });
const unknownPart = (cls) => ({ nodes: undefined, cls });
/** A new array of parts (`Object.values(T)`): a write of the array itself
 * changes none of them. `pair`: a `[key, value]` of `Object.entries(T)`. */
const newArrayPart = (elements, pair = false) => ({ nodes: undefined, cls: DATA, elements, pair });

/** The class a part is at most. */
function partClass(part) {
  if (!part.nodes) return part.cls;
  let c = PRIM; // `null`: a primitive
  for (const n of part.nodes) if (n !== null) c = Math.max(c, classOf(n, undefined));
  return c;
}

/** A part from expressions: each made of what it names. */
function partFrom(exprs, fallback) {
  const nodes = [];
  for (const x of exprs) {
    const made = x === null ? null : madeOf(x);
    if (made === undefined || nodes.length >= MAX_PARTS) return unknownPart(fallback);
    nodes.push(made);
  }
  return partOf(nodes, fallback);
}

/** An array or object literal's members, once per literal: `spread`, a
 * spread or computed member (its members are not all written out);
 * `byName`, an object's members by name. */
const literalMemo = new Map();
function literalInfo(n) {
  let info = literalMemo.get(n);
  if (info) return info;
  if (ts.isArrayLiteralExpression(n)) {
    info = { spread: n.elements.some(ts.isSpreadElement) };
  } else {
    const byName = new Map();
    let spread = false;
    for (const p of n.properties) {
      if (ts.isSpreadAssignment(p) || !p.name || ts.isComputedPropertyName(p.name)) {
        spread = true;
        continue;
      }
      const name = p.name.text;
      if (!byName.has(name)) byName.set(name, []);
      byName.get(name).push(p);
    }
    info = { spread, byName };
  }
  literalMemo.set(n, info);
  return info;
}

/** The part a property read of `part` gives (`key`: a name, an index, or
 * undefined for a key not known), or undefined when the read may run code
 * (a getter, a CODE value). */
function stepPart(part, key) {
  const whole = partClass(part);
  if (part.elements) {
    if (key === "length" || (part.pair && key === 0)) return partOf([null], PRIM);
    return key === undefined || typeof key === "number" ? part.elements : unknownPart(whole);
  }
  if (!part.nodes) return whole === CODE ? undefined : unknownPart(whole);
  const out = [];
  for (const n of part.nodes) {
    if (n === null) continue; // a primitive's property: a primitive or a method
    if (ts.isArrayLiteralExpression(n)) {
      const { spread } = literalInfo(n);
      if (key === "length") out.push(null);
      else if (typeof key === "number" && !spread) out.push(n.elements[key] ?? null);
      else if (key === undefined && !spread && n.elements.length <= MAX_PARTS) out.push(...n.elements);
      // Past MAX_PARTS, a literal of primitives gives a primitive (the
      // corpus' 100-name `keyName` table).
      else if (key === undefined && primitiveMembers(partOf([n], DATA))) out.push(null);
      else return unknownPart(whole);
      if (out.length > MAX_PARTS) return unknownPart(whole);
      continue;
    }
    if (ts.isObjectLiteralExpression(n)) {
      const { spread, byName } = literalInfo(n);
      if (spread) return whole === CODE ? undefined : unknownPart(whole);
      if (key === undefined && n.properties.length > MAX_PARTS && primitiveMembers(partOf([n], DATA))) {
        out.push(null);
        continue;
      }
      const members = key === undefined ? n.properties : byName.get(String(key)) ?? [];
      if (members.length > MAX_PARTS) return unknownPart(whole);
      for (const p of members) {
        if (ts.isGetAccessorDeclaration(p) || ts.isSetAccessorDeclaration(p)) return undefined;
        if (ts.isPropertyAssignment(p)) out.push(p.initializer);
        else if (ts.isShorthandPropertyAssignment(p)) out.push(p.name);
        else out.push(p);
      }
      // Not its own: from its prototype (a `__proto__` member is CODE).
      if (key !== undefined && members.length === 0) {
        if (classOf(n, undefined) === CODE) return undefined;
        out.push(null);
      }
      if (out.length > MAX_PARTS) return unknownPart(whole);
      continue;
    }
    const c = classOf(n, undefined);
    if (c === CODE) return undefined;
    return unknownPart(whole);
  }
  return partFrom(out, whole);
}

/** The part its elements are (`for (const r of ROWS)`, a callback's
 * parameter, `ROWS.find(..)`, `BY_NAME.get(k)`). */
function elementsOf(part) {
  if (part.elements) return part.elements;
  const whole = partClass(part);
  if (!part.nodes) return unknownPart(whole);
  const out = [];
  for (const n of part.nodes) {
    if (out.length > MAX_PARTS) return unknownPart(whole);
    if (n === null) {
      out.push(null);
    } else if (ts.isArrayLiteralExpression(n) && !literalInfo(n).spread && n.elements.length <= MAX_PARTS) {
      out.push(...n.elements);
    } else if (ts.isArrayLiteralExpression(n) && primitiveMembers(partOf([n], DATA))) {
      out.push(null);
    } else if (ts.isCallExpression(n) && n.arguments.length === 1
      && (globalCallee(n.expression) === "Object.keys" || globalCallee(n.expression) === "Object.getOwnPropertyNames")) {
      // Its elements are strings.
      out.push(null);
    } else if (ts.isNewExpression(n) && ts.isIdentifier(n.expression) && (n.arguments ?? []).length <= 1
      && (n.expression.text === "Map" || n.expression.text === "Set") && kindOf(n.expression).kind === "global") {
      const arg = n.arguments?.[0] ? madeOf(n.arguments[0]) : undefined;
      if (!n.arguments?.length) continue;
      if (!arg || !ts.isArrayLiteralExpression(arg) || literalInfo(arg).spread || arg.elements.length > MAX_PARTS) {
        return unknownPart(whole);
      }
      for (const x of arg.elements) {
        if (n.expression.text === "Set") out.push(x);
        else if (ts.isArrayLiteralExpression(bare(x)) && bare(x).elements.length === 2) out.push(bare(x).elements[1]);
        else return unknownPart(whole);
      }
    } else {
      return unknownPart(whole);
    }
  }
  return partFrom(out, whole);
}

/** What a name in a pattern gets of `part` when it is one of
 * `newArrayPart` (`const [, r] of Object.entries(T)`), undefined when it
 * is not, or the pattern has a default or a rest there. */
function boundPart(name, part) {
  if (!part.elements) return undefined;
  const path = [];
  for (let d = name; ts.isBindingElement(d); d = d.parent.parent) {
    if (d.initializer || d.dotDotDotToken) return undefined;
    const key = d.propertyName ?? d.name;
    path.push(ts.isArrayBindingPattern(d.parent) ? d.parent.elements.indexOf(d)
      : ts.isIdentifier(key) ? key.text : undefined);
  }
  let bound = part;
  while (path.length > 0 && bound) bound = stepPart(bound, path.pop());
  return bound;
}

/** The key of a property read when it is written out (`.name`,
 * `["name"]`, `[0]`). */
function keyOf(access) {
  if (ts.isPropertyAccessExpression(access)) return access.name.text;
  const k = bare(access.argumentExpression);
  if (ts.isStringLiteral(k) || ts.isNoSubstitutionTemplateLiteral(k)) return k.text;
  if (ts.isNumericLiteral(k) && Number.isInteger(Number(k.text))) return Number(k.text);
  return undefined;
}

const PRIMITIVE_TYPES = ts.TypeFlags.StringLike | ts.TypeFlags.NumberLike | ts.TypeFlags.BooleanLike
  | ts.TypeFlags.BigIntLike | ts.TypeFlags.EnumLike | ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void;

/** Whether the checker types `e` as a primitive (or a union of them). Asked
 * only for a part that may hold a function and is handed on. */
function primitiveTyped(e) {
  let t;
  try {
    t = checker.getTypeAtLocation(e);
  } catch (err) {
    if (err instanceof RangeError) return false;
    throw err;
  }
  const types = t.isUnion() ? t.types : [t];
  return types.every((x) => (x.flags & PRIMITIVE_TYPES) !== 0);
}

/** Whether a callback argument is a global function (`String`,
 * `Number.isFinite`): it runs no project code. */
function isGlobalFunction(a) {
  const x = bare(a);
  if (ts.isIdentifier(x)) {
    const k = kindOf(x);
    return k.kind === "global" || k.kind === "alias";
  }
  return ts.isPropertyAccessExpression(x) && globalCallee(x) !== "";
}

/** Whether this use of a module binding (`own`) or of a local holding a
 * part of one counts as a write of it (the rules above). `hold(decl,
 * part)` follows a local, loop variable or callback parameter that is
 * handed a part; `handed(fn)` notes a part handed to a project function,
 * a write when that function changes its parameter. */
function useWrites(n, part, own, hold, handed) {
  let e = n;
  let accessed = !own;
  let receiver = part;
  for (;;) {
    const p = e.parent;
    if (!p) break;
    if ((ts.isNonNullExpression(p) || ts.isParenthesizedExpression(p) || ts.isAsExpression(p)
      || ts.isSatisfiesExpression(p) || ts.isTypeAssertionExpression(p)) && p.expression === e) {
      e = p;
      continue;
    }
    if ((ts.isPropertyAccessExpression(p) || ts.isElementAccessExpression(p)) && p.expression === e) {
      receiver = part;
      part = stepPart(part, keyOf(p));
      if (part === undefined) return true;
      accessed = true;
      e = p;
      continue;
    }
    // Its values, in a new array (PR #133's review: `for (const r of
    // Object.values(TABLE)) r.n += 1` wrote nothing). One of primitives
    // shares nothing with it.
    if (ts.isCallExpression(p) && p.arguments[0] === e && VALUES_CALLS.has(globalCallee(p.expression))
      && partClass(part) === DATA) {
      if (primitiveMembers(part)) return false;
      const values = stepPart(part, undefined) ?? unknownPart(DATA);
      part = newArrayPart(globalCallee(p.expression) === "Object.entries" ? newArrayPart(values, true) : values);
      receiver = part;
      accessed = true;
      e = p;
      continue;
    }
    if (!isCallee(e)) break;
    // Called through: only a standard container method reads it.
    if (!accessed || !ts.isCallExpression(p) || !ts.isPropertyAccessExpression(bare(e)) || !containerMethod(bare(e))) {
      return true;
    }
    const method = bare(e).name.text;
    const recvClass = partClass(receiver);
    let made = recvClass;
    if (CALLBACK_METHODS.has(method) && p.arguments.length > 0) {
      // The callback is the first argument: its parameters get the
      // receiver's parts (`reduce`'s accumulator too, at most).
      const fromCallback = RESULT_FROM_CALLBACK.has(method);
      const f = bare(p.arguments[0]);
      let returned = DATA;
      if (isFunctionLike(f)) {
        const each = elementsOf(receiver);
        const env = new Map([[LOCALS_FOLLOWED, true]]);
        f.parameters.forEach((param, i) => {
          // `ROWS.reduce((acc, r) => { acc.push(r.n); return acc }, [])`:
          // the accumulator is the start value when nothing else is
          // returned (a module binding as the start value is its own use).
          if (i === 0 && REDUCERS.has(method) && p.arguments.length > 1 && returnsOnly(f, param)) {
            env.set(param, classOf(p.arguments[1], undefined));
            return;
          }
          for (const d of ts.isIdentifier(param.name) ? [param] : bindingNames(param.name)) {
            const bound = d === param ? each : boundPart(d, each) ?? each;
            hold(d, bound);
            env.set(d, partClass(bound));
          }
        });
        if (fromCallback) returned = returnClassOf(f, env);
      } else if (isGlobalFunction(f) && recvClass <= DATA) {
        // `NAMES.map(String)`
        const name = ts.isIdentifier(f) ? f.text : globalCallee(f);
        returned = !fromCallback || PRIMITIVE_CALLS.has(name) || name.startsWith("Math.") ? DATA : CODE;
      } else if (ts.isIdentifier(f) && kindOf(f).kind === "function" && recvClass <= DATA) {
        // `NAMES.map(capitalize)`: a write if it may change its parameter
        // (what it returns is followed here, `each`).
        handed(`${kindOf(f).id}\0each`);
        if (fromCallback) returned = returnClass(functionNode(f));
      } else {
        return true;
      }
      made = Math.max(made, returned);
    }
    // `rows.sort(by);` on an array of its own: the result is dropped.
    if (receiver.elements && ts.isExpressionStatement(p.parent)) return false;
    // A new array that holds no part of the binding (issue #99): what a
    // callback written here returns (one returning a part, or putting one
    // anywhere, is a write of it), or a copy of primitives. Its uses
    // after are its own.
    const fresh = (RESULT_FROM_CALLBACK.has(method) && p.arguments.length > 0 && isFunctionLike(bare(p.arguments[0]))
        && (!REDUCERS.has(method) || p.arguments.length > 1))
      || (COPY_METHODS.has(method) && primitiveMembers(receiver));
    if (PRIMITIVE_METHODS.has(method) || fresh) part = partOf([null], PRIM);
    else if (ELEMENT_METHODS.has(method)) part = elementsOf(receiver);
    else if (receiver.elements && (COPY_METHODS.has(method) || method === "sort" || method === "reverse")) part = newArrayPart(receiver.elements);
    else part = unknownPart(made);
    receiver = part;
    accessed = true;
    e = p;
  }
  if (onlyTested(e) || bindPart(e, part, own && !accessed, hold)) return false;
  const cls = partClass(part);
  const p = e.parent;
  // A part that may be a function, handed on: a read when its type is a
  // primitive (`COMMANDS.find(..)?.name`).
  if (accessed && cls > DATA) return !(cls === PLAIN && (harmless(e) || primitiveTyped(e)));
  // A DATA part is judged as the DATA binding itself (issue #99, Momus on
  // PR #100: `return TABLE.rows` let the rows out to a caller who may
  // change them, and stayed a candidate).
  if (cls === PRIM) return false;
  if (cls === CODE) return true;
  if (ts.isBinaryExpression(p) && p.right === e && p.operatorToken.kind === ts.SyntaxKind.InKeyword) return false;
  if (ts.isForInStatement(p) && p.expression === e) return false;
  // A `g` regular expression (not `y`) handed to a string method:
  // `replace`, `replaceAll`, `match` and `split` start at 0 and leave
  // `lastIndex` at 0, `search` puts it back; `matchAll` starts at
  // `lastIndex`, which only a function changing it moves (a write, so its
  // readers read changing state).
  if (ts.isCallExpression(p) && p.arguments[0] === e && globalRegex(part)) {
    const callee = bare(p.expression);
    if (ts.isPropertyAccessExpression(callee) && REGEX_STRING_METHODS.has(callee.name.text)
      && containerMethod(callee)) return false;
  }
  if (cls > DATA) return true;
  if (harmless(e)) return false;
  if (ts.isSpreadElement(p) && ts.isCallExpression(p.parent) && isGlobalFunction(p.parent.expression)) return false;
  if (copiedOnly(e, part)) return false;
  // Handed to a project function: a read when no other argument may be a
  // function it could hand it to, and the function lets none of it out
  // (judged when every function's facts are known, `handed`).
  const callee = ts.isCallExpression(p) && p.arguments.includes(e) ? bare(p.expression) : undefined;
  if (callee && ts.isIdentifier(callee) && kindOf(callee).kind === "function") {
    if (p.arguments.some((a) => a !== e && mayBeFunction(a))) return true;
    handed(kindOf(callee).id);
    return false;
  }
  return !(ts.isCallExpression(p) && p.arguments.includes(e) && READING_CALLS.has(globalCallee(p.expression)));
}

/** Whether a known part holds only primitives one level down: an array or
 * Set of primitives, an object literal whose members are primitives. Once
 * per literal: n functions spreading one object of n members stay linear. */
const primitiveMembersMemo = new Map();
function primitiveMembers(part) {
  if (!part.nodes) return false;
  for (const n of part.nodes) {
    if (n === null) continue;
    let only = primitiveMembersMemo.get(n);
    if (only === undefined) {
      only = true;
      if (ts.isObjectLiteralExpression(n)) {
        if (literalInfo(n).spread) only = false;
        for (const m of n.properties) {
          if (!only) break;
          const value = ts.isPropertyAssignment(m) ? m.initializer
            : ts.isShorthandPropertyAssignment(m) ? m.name : undefined;
          if (value === undefined || classOf(value, undefined) !== PRIM) only = false;
        }
      } else if (ts.isArrayLiteralExpression(n)) {
        only = !literalInfo(n).spread && n.elements.every((x) => classOf(x, undefined) === PRIM);
      } else {
        only = partClass(elementsOf(partOf([n], DATA))) === PRIM;
      }
      primitiveMembersMemo.set(n, only);
    }
    if (!only) return false;
  }
  return true;
}

/** Whether `e` (a DATA value) is only copied, and holds only primitives,
 * so the copy shares no part of it (issue #99, Momus on PR #100): spread
 * into an array or object literal (`[...BASE, x]`, `{ ...DEFAULTS }`),
 * `new Set(KEYWORDS)`, a source of `Object.assign`. */
function copiedOnly(e, part) {
  const p = e.parent;
  const copy = (ts.isSpreadElement(p) && ts.isArrayLiteralExpression(p.parent))
    || ts.isSpreadAssignment(p)
    || (ts.isNewExpression(p) && p.arguments?.length === 1 && p.arguments[0] === e
      && ts.isIdentifier(p.expression) && p.expression.text === "Set" && kindOf(p.expression).kind === "global")
    || (ts.isCallExpression(p) && p.arguments.indexOf(e) > 0 && globalCallee(p.expression) === "Object.assign");
  return copy && primitiveMembers(part);
}

/** Whether an argument may be a function (or a value holding one): a
 * function written there, or a type with call signatures, `any` or
 * `unknown`. */
function mayBeFunction(a) {
  const x = bare(a);
  if (isFunctionLike(x)) return true;
  if (isPrimitiveLiteral(x)) return false;
  let t;
  try {
    t = checker.getTypeAtLocation(x);
  } catch (err) {
    if (err instanceof RangeError) return true;
    throw err;
  }
  return typeMayBeFunction(t);
}

/** `mayBeFunction` of a type, once per type (Momus on PR #100's second
 * review): n calls each handed one object of n members read its members
 * n times. The checker gives one type object per type. */
const typeMayBeFunctionMemo = new Map();
function typeMayBeFunction(t) {
  let found = typeMayBeFunctionMemo.get(t);
  if (found !== undefined) return found;
  const types = t.isUnion() ? t.types : [t];
  found = types.some((y) => (y.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown | ts.TypeFlags.TypeParameter)) !== 0
    || y.getCallSignatures().length > 0
    || ((y.flags & ts.TypeFlags.Object) !== 0 && !checker.isArrayType(y) && (y.flags & PRIMITIVE_TYPES) === 0
      && y.getProperties().some(memberMayBeFunction)));
  typeMayBeFunctionMemo.set(t, found);
  return found;
}

/** Whether an object's member may be a function: a method, or a member
 * the checker types with call signatures, `any` or `unknown` (an arrow in
 * an object literal, `{ run: () => 1 }`, which the declaration alone did
 * not show). */
function memberMayBeFunction(s) {
  const d = s.valueDeclaration;
  if (d === undefined) return false;
  if (ts.isMethodDeclaration(d) || ts.isMethodSignature(d) || isFunctionLike(d)) return true;
  let m;
  try {
    m = checker.getTypeOfSymbolAtLocation(s, d);
  } catch (err) {
    if (err instanceof RangeError) return true;
    throw err;
  }
  return (m.isUnion() ? m.types : [m]).some((z) => z.getCallSignatures().length > 0
    || (z.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown)) !== 0);
}

/** Whether a project function's return type is a primitive (or a union of
 * them), by the checker, once per function: it returns no part of what it
 * is handed. */
const returnsPrimitiveMemo = new Map();
function returnsPrimitive(fn) {
  if (!fn) return false;
  if (returnsPrimitiveMemo.has(fn)) return returnsPrimitiveMemo.get(fn);
  let only = false;
  try {
    const signature = checker.getSignatureFromDeclaration(fn);
    if (signature) {
      const t = checker.getReturnTypeOfSignature(signature);
      const types = t.isUnion() ? t.types : [t];
      only = types.every((x) => (x.flags & PRIMITIVE_TYPES) !== 0);
    }
  } catch (err) {
    if (!(err instanceof RangeError)) throw err;
  }
  returnsPrimitiveMemo.set(fn, only);
  return only;
}

const REGEX_STRING_METHODS = new Set(["replace", "replaceAll", "match", "matchAll", "split", "search"]);
const REDUCERS = new Set(["reduce", "reduceRight"]);
/** Container methods returning a new array of the receiver's elements. */
const COPY_METHODS = new Set(["filter", "slice", "concat", "toSorted", "toReversed", "toSpliced", "with"]);

/** Whether every value `fn` returns is its parameter `param` (a named
 * one). */
function returnsOnly(fn, param) {
  if (!ts.isIdentifier(param.name) || !fn.body) return false;
  const isParam = (x) => {
    const e = x ? bare(x) : undefined;
    if (!e || !ts.isIdentifier(e)) return false;
    const symbol = resolved(e);
    return (symbol?.valueDeclaration ?? symbol?.declarations?.[0]) === param;
  };
  if (!ts.isBlock(fn.body)) return isParam(fn.body);
  let only = true;
  let any = false;
  const walk = (n) => {
    if (!only || isFunctionLike(n) || ts.isClassDeclaration(n) || ts.isClassExpression(n)) return;
    if (ts.isReturnStatement(n)) {
      any = true;
      if (!isParam(n.expression)) only = false;
      return;
    }
    ts.forEachChild(n, walk);
  };
  ts.forEachChild(fn.body, walk);
  return only && any;
}

/** The flags a regular expression literal or `new RegExp(.., "flags")`
 * has, or undefined. */
function regexFlags(n) {
  if (ts.isRegularExpressionLiteral(n)) return n.text.slice(n.text.lastIndexOf("/") + 1);
  if ((ts.isNewExpression(n) || ts.isCallExpression(n)) && ts.isIdentifier(n.expression)
    && n.expression.text === "RegExp" && kindOf(n.expression).kind === "global") {
    const flags = n.arguments?.[1] ? bare(n.arguments[1]) : undefined;
    if (!flags) return "";
    return ts.isStringLiteral(flags) || ts.isNoSubstitutionTemplateLiteral(flags) ? flags.text : undefined;
  }
  return undefined;
}

/** Whether a part is only regular expressions with `g` and without `y`. */
function globalRegex(part) {
  return part.nodes !== undefined && part.nodes.length > 0 && part.nodes.every((n) => {
    const flags = n === null ? undefined : regexFlags(n);
    return flags !== undefined && flags.includes("g") && !flags.includes("y");
  });
}

/** The part a module binding is: its initializer, unless something gave it
 * accessors after (`redefined`) or it is a destructured name. */
function ownPart(k) {
  const made = !k.redefined && ts.isVariableDeclaration(k.decl) && k.decl.initializer
    ? madeOf(k.decl.initializer) : undefined;
  return made ? partOf([made], k.cls ?? CODE) : unknownPart(k.cls ?? CODE);
}

/** Two parts one name may hold: the same object when `b` adds nothing. */
function mergeParts(a, b) {
  if (a.nodes && b.nodes) {
    const added = b.nodes.filter((n) => !a.nodes.includes(n));
    if (added.length === 0) return a;
    if (a.nodes.length + added.length <= MAX_PARTS) return partOf([...a.nodes, ...added], Math.max(a.cls, b.cls));
  }
  if (a.elements && b.elements && a.pair === b.pair) {
    const elements = mergeParts(a.elements, b.elements);
    return elements === a.elements ? a : newArrayPart(elements, a.pair);
  }
  const cls = Math.max(partClass(a), partClass(b));
  return !a.nodes && !a.elements && a.cls === cls ? a : unknownPart(cls);
}

/** Whether a write `parts` deep in a value lands inside one of its
 * elements, not on the value itself (`owner`: the target's owner changes,
 * as in `written`): through a copy of an array, only such a write reaches
 * the receiver's elements (`a.slice()[0].n = 1`), while `a.slice()[0] =
 * v` or `a.filter(..).push(x)` change the copy alone (issue #101, Argus's
 * note 1 and Momus's note 3 on PR #105). */
function insideElement(parts, owner) {
  return (owner ? parts - 1 : parts) >= 1;
}

/** Whether `e` takes an element out of its receiver (`ROWS.find(..)`,
 * `queue.shift()`): by a standard container method, or by a method of that
 * name on an `any`, which may be one (`const g = (...xs: any) => {
 * xs.shift().push(9); }`, PR #128's second review). */
function takesElement(e) {
  if (!ts.isCallExpression(e) || !ts.isPropertyAccessExpression(bare(e.expression))) return false;
  const method = bare(e.expression);
  if (!ELEMENT_METHODS.has(method.name.text)) return false;
  return containerMethod(method) || anyTyped(method.expression);
}

/** Whether the checker types `e` as `any`. */
function anyTyped(e) {
  try {
    return (checker.getTypeAtLocation(e).flags & ts.TypeFlags.Any) !== 0;
  } catch (err) {
    if (err instanceof RangeError) return true;
    throw err;
  }
}

/** The arguments whose elements or values a standard function or
 * constructor puts in the new object it makes (`Object.values(a)`, `new
 * Map([[1, a]])`, `Object.assign({}, a)`), else undefined. */
function copiedElements(e) {
  if (ts.isNewExpression(e)) return HOLDING_CLASSES.has(globalCallee(e.expression)) ? e.arguments ?? [] : undefined;
  if (!ts.isCallExpression(e)) return undefined;
  const name = globalCallee(e.expression);
  if (HOLDING_CALLS.has(name)) return e.arguments;
  return ELEMENT_COPIES.has(name) ? e.arguments.slice(0, 1) : undefined;
}

/** Whether a written chain goes on from `e`, a call of a
 * `NEW_ARRAY_METHODS` method, to its receiver: always when the write lands
 * inside an element (a copy shares the receiver's elements, and anything
 * else under that name may be the receiver itself), and on the copy
 * itself only when the checker does not show a copy (`any`, a class
 * extending `Array` whose `slice` may hand back the receiver), as a local
 * name holding that call is judged (`const xs = a.slice(); xs.push(1)`). */
function throughNewArray(e, parts, owner) {
  return ts.isCallExpression(e) && ts.isPropertyAccessExpression(bare(e.expression))
    && NEW_ARRAY_METHODS.has(bare(e.expression).name.text)
    && (insideElement(parts, owner) || !arrayCopy(e));
}

/** Whether `e` calls a method that hands back its receiver by name
 * (`RETURNS_RECEIVER`: `a.slice().sort(by)`, `.reverse()`): a written chain
 * goes on to the receiver at the same parts, as `rootsIn` follows a local
 * name holding it (issue #107, PR #105's second review:
 * `a.filter(..).sort(by)[0].n = 1` changes an element of `a`). By name,
 * not only the standard method: such a call already writes its receiver by
 * name (`MUTATING_METHODS`), and a project's own `sort` (a polyfill on
 * `Array.prototype` ending in `return this`) hands it back as well. */
function handsBackReceiver(e) {
  return ts.isCallExpression(e) && ts.isPropertyAccessExpression(bare(e.expression))
    && RETURNS_RECEIVER.has(bare(e.expression).name.text);
}

// Where a written chain walked inside an element (`insideElement`) ends,
// per node it passed: the root and the parts from that node on. Walks from
// such a node no longer depend on the write, so each node is walked once
// however many writes share it (`a.slice()[0].xs.pop()!.xs.pop()!..`).
const insideRoots = new Map();
// The same for a walk still on the value itself that is no owner's (the
// receiver of a writing call: `a.slice().reverse().reverse()..`, where
// every `reverse` writes the chain before it): from such a node the walk
// depends on nothing but the node either (PR #109's first review, Momus's
// item 5: a chain's cost grew with the square of its length).
const valueRoots = new Map();

/** The identifier a written chain starts from, through the standard
 * container methods that hand out a part of their receiver
 * (`ROWS.find(..).n = 1`, `BY_NAME.get(k).push(x)`), through new arrays
 * where `throughNewArray` says so and through the methods handing back
 * their receiver (`handsBackReceiver`, issue #107), or undefined; and how
 * many parts (properties, elements, those methods' results) lie between it
 * and the expression (issue #101). */
function writeRoot(expression, owner) {
  let e = expression;
  let parts = 0;
  const passed = [];
  const passedValue = [];
  let found;
  for (;;) {
    if (insideElement(parts, owner)) {
      const known = insideRoots.get(e);
      if (known) {
        found = { root: known.root, parts: parts + known.parts };
        break;
      }
      passed.push([e, parts]);
    } else if (!owner && parts === 0) {
      found = valueRoots.get(e);
      if (found) break;
      passedValue.push(e);
    }
    if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
      parts += 1;
      e = e.expression;
    } else if (ts.isNonNullExpression(e) || ts.isParenthesizedExpression(e) || ts.isAsExpression(e)
      || ts.isSatisfiesExpression(e) || ts.isTypeAssertionExpression(e)) {
      e = e.expression;
    } else if (ts.isBinaryExpression(e) && e.operatorToken.kind === ts.SyntaxKind.CommaToken) {
      e = e.right;
    } else if (takesElement(e)) {
      parts += 1;
      e = bare(e.expression).expression;
    } else if (throughNewArray(e, parts, owner) || handsBackReceiver(e)) {
      e = bare(e.expression).expression;
    } else {
      found = { root: ts.isIdentifier(e) ? e : undefined, parts };
      break;
    }
  }
  for (const [node, at] of passed) insideRoots.set(node, { root: found.root, parts: found.parts - at });
  for (const node of passedValue) valueRoots.set(node, found);
  return found;
}

/** The names a written target reaches through `eitherSide` where
 * `writeRoot` stops (`(a ?? []).push(1)`, `(first ? a : b).n = 0`, issue
 * #101), along what `writeRoot` follows, with the parts between; at most
 * PARAM_ORIGIN_CHAIN steps. `cut`: the steps ran out with sides still to
 * read, so the target may be a name that is not among `roots` (PR #109's
 * review, Argus's item 1: `(f ? a : b.slice().reverse()..)[0].n = 1` spent
 * every step on `b`'s side and never read `a`). */
function eitherSideRoots(expression, owner) {
  const roots = [];
  const stack = [[expression, 0]];
  for (let step = 0; step < PARAM_ORIGIN_CHAIN && stack.length > 0; step++) {
    const [e, parts] = stack.pop();
    if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
      stack.push([e.expression, parts + 1]);
    } else if (ts.isNonNullExpression(e) || ts.isParenthesizedExpression(e) || ts.isAsExpression(e)
      || ts.isSatisfiesExpression(e) || ts.isTypeAssertionExpression(e)) {
      stack.push([e.expression, parts]);
    } else if (takesElement(e)) {
      stack.push([bare(e.expression).expression, parts + 1]);
    } else if (throughNewArray(e, parts, owner)) {
      // An element of a `map` is what its callback hands back. This walk
      // follows less of that than `rootsIn`, so the receiver stays.
      const { expression: receiver, name } = bare(e.expression);
      stack.push([receiver, parts]);
      for (const x of arrayCopy(e) ? copySources(e) : []) {
        if (x !== receiver) stack.push([x, name.text === "flatMap" ? parts : parts - 1]);
      }
    } else if (handsBackReceiver(e)) {
      stack.push([bare(e.expression).expression, parts]);
    } else if (eitherSide(e)) {
      for (const side of eitherSide(e)) stack.push([side, parts]);
    } else if (ts.isArrayLiteralExpression(e) || ts.isObjectLiteralExpression(e)) {
      // `[...a][0].n = 1`, `({ out: a }).out.push(1)`: not the literal
      // itself, what it holds.
      if (insideElement(parts, owner)) {
        for (const [v, spread] of literalValues(e)) stack.push([v, spread ? parts : parts - 1]);
      }
    } else if (copiedElements(e)) {
      // A value of a Map or of `Object.fromEntries` was in a pair.
      const from = PAIR_CALLS.has(globalCallee(e.expression)) ? parts + 1 : parts;
      if (insideElement(parts, owner)) for (const a of copiedElements(e)) stack.push([ts.isSpreadElement(a) ? a.expression : a, from]);
    } else if (ts.isIdentifier(e)) {
      roots.push({ root: e, parts });
    }
  }
  return { roots, cut: stack.length > 0 };
}

/** Follows a part handed to a name: a `for .. of` variable gets its
 * elements; a read part bound to a local (`const h = T.f`, `h = T.f`,
 * `const { f } = T.g`) is that part. The binding itself bound to a name
 * is not followed: a write. */
function bindPart(e, part, own, hold) {
  const p = e.parent;
  const each = (decl, value) => {
    for (const d of ts.isIdentifier(decl.name) ? [decl] : bindingNames(decl.name)) hold(d, d === decl ? value : boundPart(d, value) ?? unknownPart(partClass(value)));
  };
  if (ts.isForOfStatement(p) && p.expression === e) {
    if (partClass(part) === CODE || !ts.isVariableDeclarationList(p.initializer)) return false;
    for (const d of p.initializer.declarations) each(d, elementsOf(part));
    return true;
  }
  if (own) return false;
  if (ts.isVariableDeclaration(p) && p.initializer === e) {
    each(p, part);
    return true;
  }
  if (ts.isBinaryExpression(p) && p.right === e && p.operatorToken.kind === ts.SyntaxKind.EqualsToken
    && ts.isIdentifier(bare(p.left))) {
    const k = kindOf(bare(p.left));
    if ((k.kind === "local" || k.kind === "param") && k.decl) {
      hold(k.decl, part);
      return true;
    }
  }
  return false;
}

/** The identifier a property chain starts from (`a` of `a.b[c].d`, also
 * through `<T>x` and the right of a comma, issue #107), or undefined. */
function rootOf(expression) {
  let e = expression;
  for (;;) {
    if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e) || ts.isNonNullExpression(e)
      || ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isSatisfiesExpression(e)
      || ts.isTypeAssertionExpression(e)) {
      e = e.expression;
    } else if (ts.isBinaryExpression(e) && e.operatorToken.kind === ts.SyntaxKind.CommaToken) {
      e = e.right;
    } else {
      return ts.isIdentifier(e) ? e : undefined;
    }
  }
}

const isTypePosition = (node) => ts.isPartOfTypeNode(node) || (node.parent && ts.isTypeQueryNode(node.parent));

/** Whether `node` is the name of a declaration or a property, not a use. */
function isNameOnly(node) {
  const p = node.parent;
  if (!p) return true;
  if ((ts.isPropertyAccessExpression(p) || ts.isQualifiedName(p)) && p.name === node) return true;
  if ((ts.isPropertyAssignment(p) || ts.isPropertyDeclaration(p) || ts.isMethodDeclaration(p)
    || ts.isPropertySignature(p) || ts.isGetAccessorDeclaration(p) || ts.isSetAccessorDeclaration(p)
    || ts.isEnumMember(p)) && p.name === node) return true;
  if ((ts.isVariableDeclaration(p) || ts.isParameter(p) || ts.isFunctionDeclaration(p) || ts.isFunctionExpression(p)
    || ts.isClassDeclaration(p) || ts.isInterfaceDeclaration(p) || ts.isTypeAliasDeclaration(p)
    || ts.isBindingElement(p) || ts.isImportSpecifier(p) || ts.isImportClause(p) || ts.isNamespaceImport(p)
    || ts.isExportSpecifier(p) || ts.isLabeledStatement(p) || ts.isBreakOrContinueStatement(p)) && p.name === node) return true;
  if (ts.isBindingElement(p) && p.propertyName === node) return true;
  return false;
}

// ------------------------------------------------------------ module bindings

// Every module-level binding but a function: an alias of a global (no
// state; its uses name the global), a constant primitive (nothing), else
// state. In declaration order, so an alias of an alias resolves in one step.
for (const { file, d, isConst } of moduleBindings) {
  const names = ts.isIdentifier(d.name) ? [d] : bindingNames(d.name);
  for (const e of names) {
    if (isConst && aliasOf(e) !== undefined) continue;
    const init = e === d ? d.initializer : undefined;
    if (isConst && e === d && isPrimitiveLiteral(init)) continue;
    // `const sq = square`: calling it calls the project function (issue
    // #99, Momus's note 2), no state.
    const target = isConst && e === d && init && ts.isIdentifier(bare(init)) ? kindOf(bare(init)) : undefined;
    if (target?.kind === "function") {
      functionIds.set(d, target.id);
      continue;
    }
    // `cls`: the value class of what it holds (issue #99), below.
    stateIds.set(e, {
      id: `${file}:${e.name.text}`,
      mutable: !isConst,
      // A destructured name holds a part of what the initializer makes.
      opaque: e === d ? isOpaque(init) : true,
      cls: undefined,
      redefined: false,
      init: d.initializer,
    });
  }
}

// A getter or prototype put on a module binding at module level
// (`Object.defineProperty(D, "v", { get() {..} })`): its property reads run
// code too.
const ACCESSOR_CALLS = new Set(["Object.defineProperty", "Object.defineProperties", "Object.setPrototypeOf",
  "Reflect.defineProperty", "Reflect.setPrototypeOf"]);
for (const sf of program.getSourceFiles()) {
  if (!isProjectFile(sf)) continue;
  for (const statement of sf.statements) {
    const call = ts.isExpressionStatement(statement) ? bare(statement.expression) : undefined;
    if (!call || !ts.isCallExpression(call) || call.arguments.length === 0) continue;
    const callee = bare(call.expression);
    const setsAccessor = ACCESSOR_CALLS.has(globalCallee(callee))
      || (ts.isPropertyAccessExpression(callee) && /^__define[GS]etter__$/.test(callee.name.text));
    if (!setsAccessor) continue;
    const target = ACCESSOR_CALLS.has(globalCallee(callee)) ? call.arguments[0] : callee.expression;
    const root = rootOf(bare(target));
    const k = root ? kindOf(root) : undefined;
    if (k?.kind === "state") stateIds.get(k.decl).redefined = true;
  }
}

/** A module binding's class, worked out when first asked (a binding may
 * name one declared later or in another file); one that names itself
 * through others is CODE. */
function stateClass(decl) {
  const entry = stateIds.get(decl);
  if (entry.cls !== undefined) return entry.cls;
  if (entry.computing) return CODE;
  entry.computing = true;
  try {
    entry.cls = entry.redefined || !ts.isVariableDeclaration(decl) ? CODE : classOf(decl.initializer, undefined);
  } finally {
    entry.computing = false;
  }
  return entry.cls;
}

for (const decl of stateIds.keys()) stateClass(decl);
classesKnown = true;

// ------------------------------------------------------------ one function

function factsOf(entry) {
  const { node, sf } = entry;
  const file = relOf(sf);
  const calls = new Set();
  const classes = new Set();
  const external = new Set();
  // The lists of more than one outside module it names (`addOutside`).
  const externalLists = new Set();
  const outside = (names) => addOutside(names, external, externalLists);
  const builtins = new Set();
  const readsState = new Set();
  const writesState = new Set();
  const mutatedParams = new Set();
  const params = node.parameters.map((p, i) => {
    const named = ts.isIdentifier(p.name);
    return {
      name: named ? p.name.text : `arg${i}`,
      kind: p.dotDotDotToken ? "var_positional" : named ? "positional" : "pattern",
      default: p.initializer !== undefined || p.questionToken !== undefined,
    };
  });
  const paramDecls = new Set(node.parameters.filter((p) => ts.isIdentifier(p.name)));
  let loopDepth = 0;
  // Locals, loop variables and callback parameters handed a part of an
  // opaque module binding (issue #99): declaration -> { part, ids, next,
  // writes, handed }. `next`: the locals its uses hand it on to.
  const held = new Map();
  const pending = [];
  const localUses = new Map(); // local or parameter declaration -> its uses
  // Declarations a written chain starts from, with how deep in the value
  // the write lands (issue #101): 0 when it changes the value itself
  // (`xs.push(1)`, `xs[0] = v`, `r.n = 1`), 1 when it changes something
  // inside it (`xs[0].n = 1`). Through a copy of a parameter's array
  // (`a.slice()`), only the latter changes the parameter.
  const localWrites = new Map();
  const noteWrite = (decl, parts, owner) => {
    const level = Math.min(1, Math.max(0, owner ? parts - 1 : parts));
    localWrites.set(decl, Math.max(localWrites.get(decl) ?? 0, level));
  };
  // A written target whose either-side walk was cut (`eitherSideRoots`).
  let cutWrite = false;
  // What the name a written chain starts from is, once per name: resolving
  // it climbs from the name to its scope, through every link of the chain
  // around it, and every writing link of `a.reverse().reverse()..` ends at
  // the same `a`.
  const rootKinds = new Map();
  const rootKind = (identifier) => {
    let k = rootKinds.get(identifier);
    if (!k) rootKinds.set(identifier, (k = kindOf(identifier)));
    return k;
  };
  const handedTo = new Set(); // "state id\0function id"
  const holdInto = (decl, part, from) => {
    let h = held.get(decl);
    if (!h) {
      h = { part, ids: new Set(), next: new Set(), writes: false, handed: new Set() };
      held.set(decl, h);
      pending.push(decl);
    } else {
      const merged = mergeParts(h.part, part);
      if (merged !== h.part) {
        h.part = merged;
        pending.push(decl);
      }
    }
    if (typeof from === "string") h.ids.add(from);
    else from.next.add(decl);
  };
  // A written chain's root: a parameter (changed in place), module state,
  // or a local holding a part of it.
  // `owner`: the target's owner changes (an assignment or `delete` of
  // `xs[0]` changes `xs`), not the target's value (`xs.push(1)`).
  const written = (target, owner = false) => {
    const { root: r, parts } = writeRoot(target, owner);
    if (!r) {
      // Either side of `??`, `||` or `?:`, or the right of `&&` (issue
      // #101), or what a literal or a new array holds (issue #124,
      // `Object.values(TABLE)[0].n = 1`): what is named there is written.
      const { roots, cut } = eitherSideRoots(target, owner);
      for (const { root: x, parts: p } of roots) {
        const k = rootKind(x);
        if ((k.kind === "local" || k.kind === "param") && k.decl) noteWrite(k.decl, p, owner);
        else if (k.kind === "state") writesState.add(k.id);
      }
      // Sides left unread (`cut`): which name is written is not known, so
      // every name this walk could have noted is written: each parameter
      // (a local holding a part of one adds nothing to that), and each
      // local holding a part of module state (`cutWrite`). Module state
      // named there itself is judged by its use when the walk is cut.
      if (cut) {
        cutWrite = true;
        for (const param of params) mutatedParams.add(param.name);
      }
      return;
    }
    const k = rootKind(r);
    if (k.kind === "param" && paramDecls.has(k.decl)) mutatedParams.add(k.decl.name.text);
    else if (k.kind === "state") writesState.add(k.id);
    if ((k.kind === "local" || k.kind === "param") && k.decl) noteWrite(k.decl, parts, owner);
  };
  // Local or parameter declaration -> the slots of the values assigned to
  // it after it is declared, with `whole` (`assignedTargets`).
  const assignedValues = new Map();
  const patternDefaults = new Set();
  // `from`: the value, or for a loop's target (not `whole`) what holds it.
  const assignedName = (target, from, whole = true) => {
    assignedTargets(target, { from, up: undefined, taken: -1 }, whole, patternDefaults, (t, slot, all) => {
      let e = t;
      while (ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e)) e = e.expression;
      const name = bare(e);
      const k = ts.isIdentifier(name) ? kindOf(name) : undefined;
      if (e !== name || !k) written(e, true);
      else if (k.kind === "state") writesState.add(k.id);
      if (!slot.from || !k || (k.kind !== "local" && k.kind !== "param") || !k.decl) return;
      if (!assignedValues.has(k.decl)) assignedValues.set(k.decl, []);
      assignedValues.get(k.decl).push([slot, all]);
    });
  };
  // A use of what `k` names at `n`: an identifier, or a namespace's member
  // read (`o.name`).
  const use = (n, k, name) => {
    if (k.kind === "function") calls.add(k.id);
    else if (k.kind === "class") classes.add(k.id);
    else if (k.kind === "external") outside(k.names);
    else if (k.kind === "state") {
      readsState.add(k.id);
      // Its initializer's globals (`const NOW = Date.now()`; through
      // a property, `let m = Math` then `m.random` is `Math.random`); a
      // call through what it holds may change it (`nextId()`,
      // `re.test(s)`).
      const p = n.parent;
      const prop = ts.isPropertyAccessExpression(p) && p.expression === n ? p.name.text : undefined;
      const init = initNames(k.decl);
      for (const g of init.globals) {
        builtins.add(g);
        if (prop !== undefined && !g.includes(".")) builtins.add(`${g}.${prop}`);
      }
      // The outside modules its initializer needs and a core cannot write
      // (`const home = homedir()`, issue #353): the function reads what
      // only they give.
      for (const m of init.external) external.add(m);
      for (const list of init.lists) externalLists.add(list);
      // What the function does with it (issue #99, above `harmless`).
      if (k.opaque) {
        const hold = (decl, part) => holdInto(decl, part, k.id);
        const handed = (fn) => handedTo.add(`${k.id}\0${fn}`);
        if (useWrites(n, ownPart(k), true, hold, handed)) writesState.add(k.id);
      }
    } else if ((k.kind === "local" || k.kind === "param") && k.decl && ts.isIdentifier(n)) {
      let uses = localUses.get(k.decl);
      if (!uses) localUses.set(k.decl, (uses = []));
      uses.push(n);
    } else if (k.kind === "alias") {
      // `out.log(..)` with `const out = console`: `console.log`.
      builtins.add(k.name);
      const p = n.parent;
      if (!k.name.includes(".") && ts.isPropertyAccessExpression(p) && p.expression === n) {
        builtins.add(`${k.name}.${p.name.text}`);
      }
    } else if (k.kind === "namespace" || k.kind === "unknown") {
      const read = k.kind === "namespace" ? namespaceRead(n) : undefined;
      const exports = read ? exportsOf(k.symbol) : undefined;
      if (read && exports.has(read.name) && exports.get(read.name) !== undefined) {
        // `io.readFileSync`, `io` being a file that passes `node:fs` on, is
        // a use of `fs` (issue #353).
        const member = passedOn(exportOf(k.symbol, read.name), read.node)
          ?? symbolKind(exports.get(read.name), read.name);
        use(read.node, member, read.name);
      } else {
        // Handed on, a computed key, spread, a name it does not export, an
        // export of unknown kind: any of its exports may run or change.
        // The function writes `<module>:*` (so it is left out), and every
        // opaque binding the module exports is changed for its readers
        // (below `changed`). One entry per use, not one per export: n
        // functions handing on a module of n exports stay linear.
        writesState.add(`${k.file}:*`);
        if (k.symbol) wholesale.add(k.symbol);
      }
    } else if (k.kind === "global") {
      builtins.add(name);
      const p = n.parent;
      if (QUALIFIED_GLOBALS.has(name) && ts.isPropertyAccessExpression(p) && p.expression === n) {
        builtins.add(`${name}.${p.name.text}`);
      }
    }
  };
  const visit = (n, depth, ownThis) => {
    if (ts.isIdentifier(n)) {
      if (n.text === "arguments" && ownThis && !isNameOnly(n)) builtins.add("arguments");
      if (!isNameOnly(n) && !isTypePosition(n)) use(n, kindOf(n), n.text);
      return;
    }
    if (n.kind === ts.SyntaxKind.ThisKeyword && ownThis) builtins.add("this");
    if (ts.isTypeNode(n) && !ts.isExpressionWithTypeArguments(n)) return;
    if (ts.isCallExpression(n) && n.expression.kind === ts.SyntaxKind.ImportKeyword) builtins.add("import()");
    if (ts.isMetaProperty(n)) builtins.add(n.getText(sf));
    if (isAssignment(n) && !patternDefaults.has(n)) {
      assignedName(n.left, VALUE_ASSIGNMENTS.has(n.operatorToken.kind) ? n.right : undefined);
    }
    if ((ts.isPrefixUnaryExpression(n) || ts.isPostfixUnaryExpression(n))
      && (n.operator === ts.SyntaxKind.PlusPlusToken || n.operator === ts.SyntaxKind.MinusMinusToken)) assignedName(n.operand);
    if (ts.isDeleteExpression(n)) written(n.expression, true);
    if (ts.isCallExpression(n)) {
      const callee = n.expression;
      if (ts.isPropertyAccessExpression(callee)) {
        const method = callee.name.text;
        if (MUTATING_METHODS.has(method)) written(callee.expression);
        if (LOCALE_METHODS.has(method)) builtins.add(method);
        const full = ts.isIdentifier(callee.expression) ? `${callee.expression.text}.${method}` : "";
        if (MUTATING_FUNCTIONS.has(full) && n.arguments.length > 0) written(n.arguments[0]);
      }
    }
    if (ts.isForStatement(n) || ts.isForInStatement(n) || ts.isForOfStatement(n) || ts.isWhileStatement(n)
      || ts.isDoStatement(n)) {
      loopDepth = Math.max(loopDepth, depth + 1);
      if ((ts.isForInStatement(n) || ts.isForOfStatement(n)) && !ts.isVariableDeclarationList(n.initializer)) {
        assignedName(n.initializer, ts.isForOfStatement(n) ? n.expression : undefined, false);
      }
      ts.forEachChild(n, (c) => visit(c, depth + 1, ownThis));
      return;
    }
    if (isFunctionLike(n) && n !== node) {
      // A closure moves with the function; its own loops count from 0 and
      // a non-arrow function has its own `this`.
      ts.forEachChild(n, (c) => visit(c, 0, ownThis && ts.isArrowFunction(n)));
      return;
    }
    if (ts.isClassDeclaration(n) || ts.isClassExpression(n)) {
      ts.forEachChild(n, (c) => visit(c, depth, false));
      return;
    }
    ts.forEachChild(n, (c) => visit(c, depth, ownThis));
  };
  const ownThis = !ts.isArrowFunction(node) && entry.owner === null;
  if (node.body) ts.forEachChild(node, (c) => {
    if (c === node.body || node.parameters.includes(c)) visit(c, 0, ownThis);
  });
  // The uses of what was handed a part, until no part grows; a part only
  // grows (at most MAX_PARTS nodes, then its class), so this ends.
  while (pending.length > 0) {
    const decl = pending.pop();
    const h = held.get(decl);
    for (const n of localUses.get(decl) ?? []) {
      const hold = (d, part) => holdInto(d, part, h);
      const handed = (fn) => h.handed.add(fn);
      if (useWrites(n, h.part, false, hold, handed)) h.writes = true;
    }
  }
  // Which bindings each one holds a part of, along `next`.
  const reach = [...held.keys()];
  while (reach.length > 0) {
    const h = held.get(reach.pop());
    for (const d of h.next) {
      const t = held.get(d);
      const before = t.ids.size;
      for (const id of h.ids) t.ids.add(id);
      if (t.ids.size !== before) reach.push(d);
    }
  }
  for (const [decl, h] of held) {
    // Sorting or adding to an array made for the name changes nothing else,
    // but the key of a pair may no longer come first (`p.reverse()`).
    const changed = h.part.elements && !h.part.pair ? localWrites.get(decl) > 0 : localWrites.has(decl);
    if (h.writes || changed || cutWrite) for (const id of h.ids) writesState.add(id);
    for (const fn of h.handed) for (const id of h.ids) handedTo.add(`${id}\0${fn}`);
  }
  for (const name of paramsChangedThroughOtherNames(node, params, localWrites, localUses, assignedValues, builtins)) {
    mutatedParams.add(name);
  }
  const isAsync = hasModifier(node, ts.SyntaxKind.AsyncKeyword);
  const start = coverageStart(node, sf);
  const line = lineOf(sf, start);
  const endLine = lineOf(sf, node.getEnd());
  return {
    id: entry.id,
    file,
    name: entry.name,
    qualname: entry.owner === null ? entry.name : `${entry.owner}.${entry.name}`,
    line,
    code_line: line,
    end_line: endLine,
    lines: endLine - line + 1,
    decorators: [],
    params,
    method: entry.owner !== null,
    is_async: isAsync,
    generator: node.asteriskToken !== undefined,
    nested: false,
    one_line: false,
    loop_depth: loopDepth,
    calls: [...calls].filter((c) => c !== entry.id).sort(),
    classes: [...classes].sort(),
    external: mergedNames(external, externalLists),
    builtins: [...builtins].sort(),
    reads_state: [...readsState].sort(),
    writes_state: [...writesState].sort(),
    mutated_params: [...mutatedParams].sort(),
    reads_changing_state: [],
    return_shapes: [],
    class_values: null,
    // Dropped before output: parts of module bindings handed to project
    // functions, a write when the function changes its parameter.
    handed_state: [...handedTo].map((s) => s.split("\0")),
  };
}

// How many steps a written target is followed through in place (`(a ??
// []).push(1)`). The locals a parameter is followed through (`const b = a;
// const c = b`) have no such limit: each declaration of the function and
// each expression it came from is looked at once per level, so the walk
// stays linear in the function's size however long the chain is. (What the
// checker takes to type each name is its own: more for names used before
// they are declared.)
const PARAM_ORIGIN_CHAIN = 64;
const REDUCE_METHODS = new Set(["reduce", "reduceRight"]);
// Array methods that hand back the array they were called on.
const RETURNS_RECEIVER = new Set(["sort", "reverse", "fill", "copyWithin"]);
// Array methods that make a new array of the receiver's elements
// (`COPY_METHODS`, and what `splice` takes out) or of values made from them
// (issue #101): changing that array changes no parameter, changing one of
// its elements may. (That `splice` changes its receiver is
// `MUTATING_METHODS`' to say.)
const NEW_ARRAY_METHODS = new Set([...COPY_METHODS, "splice", "map", "flat", "flatMap"]);

/** Whether a method call makes a new array (`NEW_ARRAY_METHODS` of a
 * receiver the checker types as an array, `arrayTyped`). */
function arrayCopy(call) {
  const method = bare(call.expression);
  if (!NEW_ARRAY_METHODS.has(method.name.text) || replacedArrayMethod(method.name.text)) return false;
  try {
    return arrayTyped(checker.getNonNullableType(checker.getTypeAtLocation(method.expression)), 0);
  } catch (err) {
    if (err instanceof RangeError) return false;
    throw err;
  }
}

/** The expressions an element of the new array `call` makes (`arrayCopy`
 * asked first) may be a part of: its receiver, but for a `map` or `flatMap`
 * of an array of primitives what the callback written there hands back
 * (`ks.map((k) => m[k])`, `names.map((k) => [k, []])`, issue #124). With
 * the receiver as well when that is not all followed (`ks.map((k) =>
 * lookup(m, k))`, PR #133's review): the function is then left out, by the
 * wrong name. */
const copySourcesMemo = new Map();
function copySources(call) {
  let sources = copySourcesMemo.get(call);
  if (sources) return sources;
  const method = bare(call.expression);
  sources = [method.expression];
  const fn = call.arguments.length > 0 ? bare(call.arguments[0]) : undefined;
  if (fn && isFunctionLike(fn) && RESULT_FROM_CALLBACK.has(method.name.text) && primitiveElements(method.expression)) {
    const returned = returnedExpressions(fn);
    sources = !fn.asteriskToken && returned.every(followedToParameters) ? returned : [...sources, ...returned];
  }
  copySourcesMemo.set(call, sources);
  return sources;
}

/** Whether all `value` may hold is new, a primitive, or a part of a
 * parameter of the function that `rootsIn` finds. Yes only for what is
 * listed here: not what a function returns, a local or a callback's own
 * parameter holds, an accessor or a method of a literal hands back, or an
 * argument brings in (`argumentsStayOut`). */
function followedToParameters(value) {
  const stack = [value];
  while (stack.length > 0) {
    const e = bare(stack.pop());
    const sides = eitherSide(e);
    if (sides) {
      stack.push(...sides);
    } else if (ts.isArrayLiteralExpression(e) || ts.isObjectLiteralExpression(e)) {
      if (e.properties?.some((m) => ts.isMethodDeclaration(m) || ts.isAccessor(m))) return false;
      for (const [v] of literalValues(e)) stack.push(v);
    } else if (primitiveValue(e)) {
      continue;
    } else if (copiedElements(e)) {
      // `Array.from(x, f)` holds what `f` returns.
      if (ts.isCallExpression(e) && globalCallee(e.expression) === "Array.from" && e.arguments.length > 1) return false;
      for (const x of copiedElements(e)) stack.push(ts.isSpreadElement(x) ? x.expression : x);
    } else if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
      stack.push(e.expression);
    } else if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(bare(e.expression))) {
      const sources = arrayCopy(e) ? copySources(e) : [bare(e.expression).expression];
      if (!argumentsStayOut(e, sources)) return false;
      for (const x of sources) stack.push(x);
    } else if (!ts.isIdentifier(e) || !ownParameter(e)) {
      return false;
    }
  }
  return true;
}

/** Whether a name is a parameter of a function facts are made for, not of
 * a callback in it: what a callback is called with is not known here. */
function ownParameter(identifier) {
  const k = kindOf(identifier);
  return k.kind === "param" && functionIds.has(k.decl.parent);
}

/** Whether the result of a method call holds nothing its arguments bring
 * in, given where its elements come from (`copySources`): each argument
 * is a primitive, or a callback that a standard method only asks about the
 * elements (`filter`, `sort`), or one whose results are all followed. A
 * callback given new objects to hold things in (`[[]].filter((o) =>
 * o.push(m[k]))`) is none of these. */
function argumentsStayOut(call, sources) {
  const { expression: receiver, name } = bare(call.expression);
  return call.arguments.every((argument) => {
    const x = bare(argument);
    if (!isFunctionLike(x)) return primitiveValue(x);
    if (RESULT_FROM_CALLBACK.has(name.text)) return !sources.includes(receiver);
    if (!CALLBACK_METHODS.has(name.text)) return false;
    let root = bare(receiver);
    while (ts.isPropertyAccessExpression(root) || ts.isElementAccessExpression(root) || ts.isCallExpression(root)) {
      root = bare(root.expression);
    }
    return (ts.isIdentifier(root) && ownParameter(root)) || primitiveElements(receiver);
  });
}

/** Whether an array (`arrayCopy` asked first) holds only primitives. */
function primitiveElements(e) {
  let type;
  try {
    type = checker.getNonNullableType(checker.getTypeAtLocation(e));
  } catch (err) {
    if (err instanceof RangeError) return false;
    throw err;
  }
  return (type.isUnion() ? type.types : [type]).every((t) => (checker.isArrayType(t) || checker.isTupleType(t))
    && checker.getTypeArguments(t).every((x) => (x.isUnion() ? x.types : [x]).every((y) => (y.flags & PRIMITIVE_TYPES) !== 0)));
}

/** Whether every member of a type is an array, a readonly array or a
 * tuple (Momus's note 2 on PR #105): a union of them (`Row[] | Row2[]`),
 * the receiver of `a?.slice()` without `null` and `undefined`, a type
 * parameter by its constraint (`T extends Row[]`; the checker already
 * gives the constraint where `a?.slice()` reads it). Not `any` (anything
 * may be under it), and not a class extending `Array` by its declared
 * type, whose `slice` may hand back the receiver itself
 * (`checker.isArrayLikeType` takes that class). */
function arrayTyped(type, depth) {
  const members = type.isUnion() ? type.types : [type];
  return members.length > 0 && members.every((t) => {
    if (t.flags & ts.TypeFlags.TypeParameter) {
      const constraint = checker.getBaseConstraintOfType(t);
      return depth === 0 && constraint !== undefined
        && arrayTyped(checker.getNonNullableType(constraint), depth + 1);
    }
    return checker.isArrayType(t) || checker.isTupleType(t);
  });
}
// Operators whose result may be either of their sides (issue #101). `&&`
// is not one: its left is the result only when falsy (`false`, `0`, `""`,
// `null`, `undefined`), never an object a write could change (Momus's
// note 1 on PR #105).
const EITHER_SIDE = new Set([ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken]);
// Standard functions whose result is a new array of their first argument's
// elements or values (issue #124).
const ELEMENT_COPIES = new Set(["Array.from", "Object.values", "Object.entries", "Object.fromEntries"]);
// Those that put every argument, or its elements, in what they hand back.
const HOLDING_CALLS = new Set(["Array.of", "Object.assign"]);
const HOLDING_CLASSES = new Set(["Array", "Map", "Set", "WeakMap"]);
// Those that take what they hold in `[key, value]` pairs.
const PAIR_CALLS = new Set(["Map", "WeakMap", "Object.fromEntries"]);
// Assignments after which the left may be the right's value.
const VALUE_ASSIGNMENTS = new Set([ts.SyntaxKind.EqualsToken, ts.SyntaxKind.QuestionQuestionEqualsToken,
  ts.SyntaxKind.BarBarEqualsToken, ts.SyntaxKind.AmpersandAmpersandEqualsToken]);

/** What an expression's result may be when it is one of its parts (issue
 * #101): both sides of `??` and `||`, the right of `&&` and of a comma
 * (issue #107: `(0, a)[0].n = 1`, `const c = (0, a)`), both branches of
 * `?:` (not its condition, which is only tested). An assignment (`b = (c =
 * a)`, issue #124) is the local it assigns, which holds the value and is
 * followed from there, or else its right. */
function eitherSide(e) {
  if (isAssignment(e) && VALUE_ASSIGNMENTS.has(e.operatorToken.kind)) {
    const name = bare(e.left);
    const k = ts.isIdentifier(name) ? kindOf(name) : undefined;
    if (k && (k.kind === "local" || k.kind === "param") && k.decl) return [e.left];
    return e.operatorToken.kind === ts.SyntaxKind.EqualsToken ? [e.right] : [e.left, e.right];
  }
  if (ts.isBinaryExpression(e) && EITHER_SIDE.has(e.operatorToken.kind)) return [e.left, e.right];
  if (ts.isBinaryExpression(e) && (e.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken
    || e.operatorToken.kind === ts.SyntaxKind.CommaToken)) return [e.right];
  if (ts.isConditionalExpression(e)) return [e.whenTrue, e.whenFalse];
  return undefined;
}

/** Whether a declaration is a member of the standard library's `Array` or
 * `ReadonlyArray`: not one the project or a package adds to them (`declare
 * global { interface Array<T> { tap(): T[] } }`, in a `.ts` or a `.d.ts`
 * file), nor one of `Object`. */
function standardArrayMember(decl) {
  const owner = decl.parent;
  return ts.isInterfaceDeclaration(owner) && (owner.name.text === "Array" || owner.name.text === "ReadonlyArray")
    && isLibFile(decl.getSourceFile());
}

/** Whether a method call makes a new value that shares nothing with what
 * it was called on: a method of a primitive (`arg.trim().split(..)`), or a
 * method of an array, other than one handing the array back, whose result
 * the checker types as primitives or an array of them (`weights.map(..)`,
 * `a.slice()` of numbers). Changing such a result changes no parameter
 * (the corpus's `modelPayload`, `distributeByWeight`). A project method
 * (`box.rows()`) is followed: it may hand back what it holds, also one an
 * array inherits (`Object.prototype.tap = function () { return this; }`,
 * `a.tap()`, issue #124): only a method the standard library declares on
 * the array itself, which hides one of that name further up, is fresh. A
 * `reduce` of an array of arrays or objects may hand back one of them
 * (`rows.reduce((x, y) => (x.length > y.length ? x : y))`). */
function freshStandardResult(call) {
  const method = bare(call.expression);
  const whole = declaredType(method.expression);
  if (whole && (whole.flags & ts.TypeFlags.Object) !== 0 && !checker.isArrayType(whole)) return false;
  if (primitiveTyped(method.expression)) return true;
  if (RETURNS_RECEIVER.has(method.name.text) || replacedArrayMethod(method.name.text)) return false;
  let receiver;
  let result;
  let declared;
  try {
    receiver = checker.getTypeAtLocation(method.expression);
    result = checker.getTypeAtLocation(call);
    declared = checker.getSymbolAtLocation(method.name)?.declarations;
  } catch (err) {
    if (err instanceof RangeError) return false;
    throw err;
  }
  if (!checker.isArrayType(receiver) || !declared?.some(standardArrayMember)) return false;
  const primitives = (t) => (t.isUnion() ? t.types : [t]).every((y) => (y.flags & PRIMITIVE_TYPES) !== 0);
  if (primitives(result)) return true;
  if (REDUCE_METHODS.has(method.name.text) && !primitives(checker.getTypeArguments(receiver)[0])) return false;
  return checker.isArrayType(result) && primitives(checker.getTypeArguments(result)[0]);
}

/** What the calls of a function written inside another one hand its
 * parameters (issue #124: `const walk = (n, out) => { out.push(n); .. };
 * walk(2, a)`), as `(parameter, level) => [expression, level][]` for a
 * parameter written at `level`. Its calls are those of the function itself
 * (`((b) => ..)(a)`), of its own name and of the local it is bound or
 * assigned to, also through `.call`; handed to a method, inline or by name
 * (`a.forEach(add)`), it gets parts of what the method was called on. The
 * calls of a name are read once, and each argument is handed out once per
 * level, however many functions and parameters the name stands for. */
function innerCalls(localUses) {
  // `at`: position -> what the parameter there gets, no position left out;
  // `open`: position -> what any parameter from there on may get; `handed`:
  // what the callback of a method gets, for a rest parameter counted whole.
  // `items` as [expression, level], no level for the written parameter's
  // own. `restFrom`: from there on a rest parameter has been handed `at`.
  const put = (parts, i, item) => {
    if (!parts.has(i)) parts.set(i, { items: [], taken: -1 });
    parts.get(i).items.push(item);
  };
  const callsAt = (uses) => {
    const at = new Map();
    const open = new Map();
    const handed = { items: [], taken: -1 };
    // `skip`: the arguments before the function's own (`this` in `.call`).
    const called = (args, skip) => {
      let spread;
      args.forEach((arg, i) => {
        if (ts.isSpreadElement(arg)) spread ??= Math.max(0, i - skip);
        const item = ts.isSpreadElement(arg) ? [arg.expression, 1] : [arg];
        if (spread !== undefined) put(open, spread, item);
        else if (i >= skip) put(at, i - skip, item);
      });
    };
    for (const use of uses) {
      const e = wrapped(use);
      const p = e.parent;
      if (ts.isPropertyAccessExpression(p) && p.expression === e && p.name.text === "call"
        && ts.isCallExpression(p.parent) && p.parent.expression === p) {
        called(p.parent.arguments, 1);
      } else if (ts.isCallExpression(p) && p.expression === e) {
        called(p.arguments, 0);
      } else if (ts.isCallExpression(p) && ts.isPropertyAccessExpression(bare(p.expression))) {
        const method = bare(p.expression);
        // A reduce callback's accumulator starts as the initial value, or
        // as the first element when there is none.
        const start = REDUCE_METHODS.has(method.name.text) ? p.arguments[1] : undefined;
        if (start) put(at, 0, [start]);
        put(open, start ? 1 : 0, [method.expression, 1]);
        if (start) handed.items.push([start]);
        handed.items.push([method.expression, 1]);
      }
    }
    return { at, open, handed, restFrom: at.size };
  };
  const byName = new Map();
  const byFunction = new Map();
  const callsOf = (fn) => {
    let calls = byFunction.get(fn);
    if (calls) return calls;
    byFunction.set(fn, (calls = [callsAt([fn])]));
    const names = (ts.isFunctionDeclaration(fn) || ts.isFunctionExpression(fn)) && fn.name ? [fn.name] : [];
    const e = wrapped(fn);
    const p = e.parent;
    if (ts.isVariableDeclaration(p)) names.push(p.name);
    if (ts.isBinaryExpression(p) && p.operatorToken.kind === ts.SyntaxKind.EqualsToken) names.push(bare(p.left));
    for (const name of names) {
      const decl = ts.isIdentifier(name) ? kindOf(name).decl : undefined;
      if (!decl) continue;
      if (!byName.has(decl)) byName.set(decl, callsAt(localUses.get(decl) ?? []));
      calls.push(byName.get(decl));
    }
    return calls;
  };
  return (parameter, level) => {
    const fn = parameter.parent;
    const rest = parameter.dotDotDotToken !== undefined;
    const found = [];
    // TypeScript's `this` parameter takes no argument.
    const [head] = fn.parameters;
    const i = fn.parameters.indexOf(parameter) - (ts.isIdentifier(head.name) && head.name.text === "this" ? 1 : 0);
    const take = (part) => {
      if (!part || part.taken >= level) return;
      part.taken = level;
      for (const [e, l] of part.items) found.push([e, l ?? level]);
    };
    if (parameter.initializer) found.push([parameter.initializer, level]);
    for (const calls of callsOf(fn)) {
      // A rest array is the call's own: called here, only its elements are
      // arguments. The callback of a method counts it whole, since an
      // element may leave it in a way no chain is followed through
      // (`(...xs: any) => { xs.shift().push(1); }`).
      if (rest && level === 0) {
        take(calls.handed);
        continue;
      }
      if (rest) {
        for (let j = i; j < calls.restFrom; j += 1) take(calls.at.get(j));
        calls.restFrom = Math.min(calls.restFrom, i);
      } else {
        take(calls.at.get(i));
      }
      for (const [j, part] of calls.open) if (rest || j <= i) take(part);
    }
    return found;
  };
}

/** The parameters of `node` changed through another name (issue #99,
 * Momus on PR #100's second review): a written local or loop variable
 * that holds (a part of) one (`const b = a; b.push(1)`, `for (const r of a)
 * r.n = 1`), a written parameter of a callback handed to a method of one
 * (`a.reduce((s, x) => { x.n = 0; ... })`), a written parameter of an
 * inner function called with one (`innerCalls`, issue #124), a written
 * destructured parameter (`({ rows }) => rows.push(1)`), or `arguments`. A function
 * that changes its argument is left out (`mutates_args`), and so is one
 * that hands it module state. Either side of `??` and `||`, the right of
 * `&&` and either branch of `?:` may be the value (issue #101, `const elem
 * = own ? node : node.parentNode`). A copy of an array (`NEW_ARRAY_METHODS`: `a.slice()`,
 * `entries.map(..)`) shares at most its elements: changing the copy itself
 * (`xs.push(1)`, `xs.sort()`, `xs[0] = v`) changes no parameter, changing
 * an element of it (`xs[0].n = 1`, `for (const r of xs) r.n = 1`) does
 * (issue #101, the corpus's `featuredPicks`). */
function paramsChangedThroughOtherNames(node, params, localWrites, localUses, assignedValues, builtins) {
  const names = new Set();
  if (builtins.has("arguments")) names.add("arguments");
  const nameOf = (parameter) => params[node.parameters.indexOf(parameter)]?.name;
  // The locals and parameters an expression's value may be (a part of),
  // each with the level the write lands on in it: 0 the value itself, 1
  // something inside. Through parts (level 1), assertions, `eitherSide`,
  // and method calls other than a fresh standard result: a method handing
  // back its receiver keeps the level, a copy stops a write of level 0,
  // any other gives a part. Each expression once per level.
  const rootsMemo = [new Map(), new Map()];
  const rootsIn = (e, level) => {
    let found = rootsMemo[level].get(e);
    if (found) return found;
    found = [];
    rootsMemo[level].set(e, found);
    const stack = [[e, level]];
    while (stack.length > 0) {
      const [x, l] = stack.pop();
      if (ts.isPropertyAccessExpression(x) || ts.isElementAccessExpression(x)) {
        stack.push([x.expression, 1]);
      } else if (ts.isNonNullExpression(x) || ts.isParenthesizedExpression(x) || ts.isAsExpression(x)
        || ts.isSatisfiesExpression(x) || ts.isTypeAssertionExpression(x)) {
        stack.push([x.expression, l]);
      } else if (copiedElements(x)) {
        if (l > 0) for (const a of copiedElements(x)) stack.push([ts.isSpreadElement(a) ? a.expression : a, 1]);
      } else if (ts.isCallExpression(x) && ts.isPropertyAccessExpression(bare(x.expression))) {
        const method = bare(x.expression);
        if (freshStandardResult(x)) continue;
        if (arrayCopy(x)) {
          if (l > 0) for (const from of copySources(x)) stack.push([from, 1]);
        } else {
          stack.push([method.expression, RETURNS_RECEIVER.has(method.name.text) ? l : 1]);
        }
      } else if (eitherSide(x)) {
        for (const side of eitherSide(x)) stack.push([side, l]);
      } else if (ts.isArrayLiteralExpression(x) || ts.isObjectLiteralExpression(x)) {
        if (l > 0) for (const [v] of literalValues(x)) stack.push([v, 1]);
      } else if (ts.isIdentifier(x)) {
        const k = kindOf(x);
        if ((k.kind === "local" || k.kind === "param") && k.decl) found.push([k.decl, l]);
      }
    }
    return found;
  };
  const handed = innerCalls(localUses);
  // What a declaration at `level` holds a part of: the names of `node`'s
  // parameters, and the expressions its value may come from with the level
  // there (a destructured name, a loop variable and a callback parameter
  // are parts of it).
  const sourcesOf = (d, level) => {
    const found = [];
    let decl = d;
    let l = level;
    while (decl && (ts.isBindingElement(decl) || ts.isObjectBindingPattern(decl) || ts.isArrayBindingPattern(decl))) {
      if (ts.isBindingElement(decl)) {
        if (decl.initializer) found.push([decl.initializer, l]);
        l = 1;
      }
      decl = decl.parent;
    }
    // What it was assigned later (`let b; b = a`, `[b] = a`, `for (b of
    // a)`, issue #124). Each slot is handed out once per level, whatever
    // number of names a pattern has.
    for (const [first, whole] of assignedValues.get(d) ?? []) {
      let at = whole ? level : 1;
      for (let slot = first; slot && slot.taken < at; slot = slot.up) {
        slot.taken = at;
        if (slot.from) found.push([slot.from, at]);
        at = 1;
      }
    }
    if (!decl) return found;
    if (ts.isParameter(decl)) {
      if (decl.parent === node) found.push(nameOf(decl));
      else for (const source of handed(decl, l)) found.push(source);
    } else if (ts.isVariableDeclaration(decl)) {
      const statement = decl.parent?.parent;
      if (statement && ts.isForOfStatement(statement) && statement.initializer === decl.parent) {
        found.push([statement.expression, 1]);
      } else if (decl.initializer) {
        found.push([decl.initializer, l]);
      }
    }
    return found;
  };
  // From every written declaration at once, nearest first: each
  // declaration at most once per level, which ends the walk. (It used to
  // end 8 locals away and drop what was left without a word: a parameter
  // changed through 9 names was none, issue #124.) A declaration outside
  // the function holds none of its parameters: a chain of them is not
  // walked again for every function that writes its end.
  const sf = node.getSourceFile();
  const outside = (d) => d.pos < node.pos || d.end > node.end || d.getSourceFile() !== sf;
  const levelOf = new Map(localWrites);
  let frontier = new Set(localWrites.keys());
  while (frontier.size > 0) {
    const next = new Set();
    for (const decl of frontier) {
      if (outside(decl)) continue;
      for (const source of sourcesOf(decl, levelOf.get(decl))) {
        if (typeof source === "string") {
          names.add(source);
          continue;
        }
        for (const [d, l] of rootsIn(source[0], source[1])) {
          if ((levelOf.get(d) ?? -1) < l) {
            levelOf.set(d, l);
            next.add(d);
          }
        }
      }
    }
    frontier = next;
  }
  return names;
}

/** The values an array or object literal holds that a write may reach
 * (issue #124: `walk({ out: a })`, `for (const c of [a.x, a.y]) c.n = 1`,
 * `[...a][0].n = 1`), each with whether it is spread, so that the literal
 * holds its parts: not what the checker types as primitives. It is
 * asked about neither a literal nor an expression with sides, only about
 * the sides: for one inside n others it reads the n around it, again for
 * each of them. */
function literalValues(literal) {
  const stack = [];
  for (const x of ts.isArrayLiteralExpression(literal) ? literal.elements : literal.properties) {
    if (ts.isSpreadElement(x) || ts.isSpreadAssignment(x)) stack.push([x.expression, true]);
    else if (ts.isPropertyAssignment(x)) stack.push([x.initializer, false]);
    else if (ts.isShorthandPropertyAssignment(x)) stack.push([x.name, false]);
    else if (ts.isExpression(x) && !ts.isOmittedExpression(x)) stack.push([x, false]);
  }
  const found = [];
  while (stack.length > 0) {
    const [value, spread] = stack.pop();
    const e = bare(value);
    const sides = eitherSide(e);
    if (sides) for (const side of sides) stack.push([side, spread]);
    else if (ts.isArrayLiteralExpression(e) || ts.isObjectLiteralExpression(e) || !primitiveValue(e)) found.push([e, spread]);
  }
  return found;
}

/** Whether a value put in a literal is a primitive by its type, the declared
 * one where there is one. A member of another literal is not asked about:
 * that reads the literal again. */
function primitiveValue(e) {
  let root = e;
  while (ts.isPropertyAccessExpression(root) || ts.isElementAccessExpression(root)) root = bare(root.expression);
  if (ts.isArrayLiteralExpression(root) || ts.isObjectLiteralExpression(root)) return false;
  const type = declaredType(e);
  return type ? primitiveType(type) : primitiveTyped(e);
}
function primitiveType(type) {
  return (type.isUnion() ? type.types : [type]).every((x) => (x.flags & PRIMITIVE_TYPES) !== 0);
}
/** The type a name, its members and what its methods give (`s`, `s.row`,
 * `s.rows[0]`, `s.at(0)`) are declared with, from the type written in an
 * assertion on the way (`(s as T).row`); none for any other expression. The
 * type one has at its place is worked out from every statement before it
 * (16,000 locals each holding one `let` took 10 seconds, PR #133's review).
 * A guard may have added members since (`"row" in c`, one arm of a union),
 * so `c[k]` counts as a primitive only when `k` names declared members
 * alone, and is `any` otherwise. */
function declaredType(e) {
  const steps = [];
  let root = e;
  for (;;) {
    if (ts.isPropertyAccessExpression(root) || ts.isElementAccessExpression(root) || ts.isCallExpression(root)) steps.push(root);
    else if (bare(root) === root || (assertedType(root) && !ts.isConstTypeReference(assertedType(root)))) break;
    root = root.expression;
  }
  try {
    const name = ts.isIdentifier(root) ? symbolAt(root) : undefined;
    let type = assertedType(root) ? checker.getTypeFromTypeNode(assertedType(root)) : name && checker.getTypeOfSymbol(name);
    while (type && steps.length > 0 && (type.flags & ts.TypeFlags.Any) === 0) {
      const step = steps.pop();
      const owner = checker.getNonNullableType(type);
      if (ts.isCallExpression(step)) {
        const signatures = checker.getSignaturesOfType(owner, ts.SignatureKind.Call);
        type = signatures.length === 1 && !signatures[0].typeParameters
          ? checker.getReturnTypeOfSignature(signatures[0]) : undefined;
      } else {
        type = memberType(owner, keyOf(step));
        if (type && keyOf(step) === undefined && primitiveType(type) && !keysDeclared(owner, step.argumentExpression)) {
          type = checker.getAnyType();
        }
      }
    }
    return type;
  } catch (err) {
    if (err instanceof RangeError) return undefined;
    throw err;
  }
}
function assertedType(e) {
  return ts.isAsExpression(e) || ts.isTypeAssertionExpression(e) ? e.type : undefined;
}
/** Whether every key `argument` may be is one `owner` declares, so no guard
 * makes `owner[argument]` read a member the declared type leaves out: in one
 * arm of a union `e[k]` may read what the arms do not share. An index
 * signature covers any key; a type parameter may hold more than it says. */
function keysDeclared(owner, argument) {
  if ((owner.flags & PRIMITIVE_TYPES) !== 0 || checker.isArrayType(owner) || checker.isTupleType(owner)) return true;
  if ((owner.isIntersection() ? owner.types : [owner]).some((t) => (t.flags & ts.TypeFlags.Instantiable) !== 0)) return false;
  if (checker.getIndexInfosOfType(owner).length > 0) return true;
  const key = declaredType(argument);
  return key !== undefined && (key.isUnion() ? key.types : [key]).every((t) =>
    (t.isStringLiteral() || t.isNumberLiteral()) && checker.getPropertyOfType(owner, String(t.value)) !== undefined);
}
/** The type a member is declared with. A key that is not written out
 * (`c[k]`) may read any named member besides what the index signatures give,
 * so `{ [k: string]: string } & { row: Row }` gives `any` for it: judged by
 * the signature alone, the `Row` counted as a string (PR #133's third
 * review). */
function memberType(owner, key) {
  const member = key === undefined ? undefined : checker.getPropertyOfType(owner, String(key));
  if (member) return checker.getTypeOfSymbol(member);
  if (key === undefined && membersOfAnyKey.has(owner)) return membersOfAnyKey.get(owner);
  const held = new Set(checker.getIndexInfosOfType(owner)
    .filter((info) => typeof key !== "string" || (info.keyType.flags & ts.TypeFlags.Number) === 0).map((info) => info.type));
  if (key === undefined && !checker.isArrayType(owner) && !checker.isTupleType(owner) && (owner.flags & PRIMITIVE_TYPES) === 0) {
    for (const p of checker.getPropertiesOfType(owner)) held.add(checker.getTypeOfSymbol(p));
  }
  const types = [...held];
  const type = types.length < 2 || types.every(primitiveType) ? types[0] : checker.getAnyType();
  if (key === undefined) membersOfAnyKey.set(owner, type);
  return type;
}

/** Where V8's coverage starts a function: its `function` (or `async`)
 * keyword, a method's name, an arrow's first token. */
function coverageStart(node, sf) {
  if (ts.isFunctionDeclaration(node) || ts.isFunctionExpression(node)) {
    const keyword = node.getChildren(sf).find((c) => c.kind === ts.SyntaxKind.FunctionKeyword);
    const asyncKeyword = (ts.getModifiers(node) ?? []).find((m) => m.kind === ts.SyntaxKind.AsyncKeyword);
    return (asyncKeyword ?? keyword ?? node).getStart(sf);
  }
  if (ts.isArrowFunction(node)) return node.getStart(sf);
  return node.name ? node.name.getStart(sf) : node.getStart(sf);
}

/** Where `--cpu-prof` names a function: its parameter list's `(`. */
function profileStart(node, sf) {
  const paren = node.getChildren(sf).find((c) => c.kind === ts.SyntaxKind.OpenParenToken);
  const at = paren ? paren.getStart(sf) : node.parameters[0]?.getStart(sf) ?? node.getStart(sf);
  const lc = sf.getLineAndCharacterOfPosition(at);
  return [lc.line, lc.character];
}

// ------------------------------------------------------------ module level

/** The first line of a module that runs code when it is imported (a call
 * of the program or the outside world, a loop, a bare expression), or
 * undefined: the function comparison imports a chosen function's module. */
function runsAtImport(sf) {
  const runs = (n) => {
    let found = false;
    const walk = (c) => {
      if (found) return;
      if (isFunctionLike(c) || ts.isClassDeclaration(c) || ts.isClassExpression(c)) return;
      if (ts.isIdentifier(c) && !isNameOnly(c) && !isTypePosition(c)) {
        const k = kindOf(c);
        const callee = c.parent && (ts.isCallExpression(c.parent) || ts.isNewExpression(c.parent)) && c.parent.expression === c;
        if ((callee && (k.kind === "function" || k.kind === "class")) || k.kind === "external"
          || (k.kind === "global" && IO_GLOBALS.has(c.text))) {
          found = true;
          return;
        }
      }
      ts.forEachChild(c, walk);
    };
    walk(n);
    return found;
  };
  for (const s of sf.statements) {
    if (ts.isImportDeclaration(s) || ts.isInterfaceDeclaration(s) || ts.isTypeAliasDeclaration(s)
      || ts.isFunctionDeclaration(s) || ts.isClassDeclaration(s) || ts.isEnumDeclaration(s)
      || ts.isModuleDeclaration(s) || ts.isEmptyStatement(s) || (ts.isExportDeclaration(s) && !s.moduleSpecifier)) continue;
    if (ts.isExportDeclaration(s)) continue;
    if (ts.isExpressionStatement(s) || ts.isIterationStatement(s, false) || ts.isThrowStatement(s)
      || ts.isTryStatement(s) || ts.isLabeledStatement(s) || ts.isBlock(s)) return lineOf(sf, s.getStart(sf));
    if (runs(s)) return lineOf(sf, s.getStart(sf));
  }
  return undefined;
}

/** Module state that code outside the functions changes (top-level statements). */
function topLevelWrites(sf, into) {
  const note = (target) => {
    let e = target;
    while (ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e)) e = e.expression;
    const r = ts.isIdentifier(e) ? e : rootOf(e);
    if (!r) return;
    const k = kindOf(r);
    if (k.kind === "state") into.add(k.id);
  };
  const patternDefaults = new Set();
  const noteAssigned = (target) => assignedTargets(target, undefined, true, patternDefaults, note);
  // A project function's changes are its own facts. Any other function at
  // module level may run later and is not followed as a function: an
  // `export default` arrow or anonymous function, an object literal's
  // method, a constructor, a callback handed at import. Its changes count
  // as the module's (issue #99, Argus on PR #100's second review): a
  // reader of what it changes reads changing state.
  const walk = (n) => {
    if (functionIds.has(n)) return;
    // A namespace (or an export of unknown kind) held, handed on or spread
    // at module level (`const NS = o`, Argus's D3 on PR #100's second
    // review): any of its module's exports may change through it, as when
    // a function hands it on. A member read (`o.COUNTS`) is not.
    if (ts.isIdentifier(n)) {
      if (!isNameOnly(n) && !isTypePosition(n) && !ts.isNamespaceExport(n.parent)) {
        const k = kindOf(n);
        if (((k.kind === "namespace" && !namespaceRead(n)) || k.kind === "unknown") && k.symbol) {
          wholesale.add(k.symbol);
        }
      }
      return;
    }
    if (isAssignment(n) && !patternDefaults.has(n)) noteAssigned(n.left);
    if ((ts.isForInStatement(n) || ts.isForOfStatement(n)) && !ts.isVariableDeclarationList(n.initializer)) {
      noteAssigned(n.initializer);
    }
    if ((ts.isPrefixUnaryExpression(n) || ts.isPostfixUnaryExpression(n))
      && (n.operator === ts.SyntaxKind.PlusPlusToken || n.operator === ts.SyntaxKind.MinusMinusToken)) note(n.operand);
    if (ts.isDeleteExpression(n)) note(n.expression);
    if (ts.isCallExpression(n) && ts.isPropertyAccessExpression(n.expression)) {
      if (MUTATING_METHODS.has(n.expression.name.text)) note(n.expression.expression);
      const full = ts.isIdentifier(n.expression.expression) ? `${n.expression.expression.text}.${n.expression.name.text}` : "";
      if (MUTATING_FUNCTIONS.has(full) && n.arguments.length > 0) note(n.arguments[0]);
    }
    ts.forEachChild(n, walk);
  };
  for (const s of sf.statements) walk(s);
}

const out = [];
const positions = {};
const startLines = new Map();
for (const entry of functions) {
  const f = factsOf(entry);
  out.push(f);
  positions[f.id] = {
    prof: profileStart(entry.node, entry.sf),
    cov: coverageStart(entry.node, entry.sf),
    shared_line: false,
  };
  const key = `${f.file}:${f.code_line}`;
  if (startLines.has(key)) {
    positions[f.id].shared_line = true;
    positions[startLines.get(key)].shared_line = true;
  } else {
    startLines.set(key, f.id);
  }
}
// A module binding or a part of one handed to a project function that may
// let it out is written by the hander (issue #99): the function returns
// what is not a primitive (Momus on PR #100: `pick(TABLE.rows)` returning
// its parameter), or it or a function it calls, directly or not, changes
// a parameter, writes module state, makes or calls a project class, or
// reaches a module outside the project.
const mayChange = new Set();
{
  const callers = new Map();
  for (const f of out) {
    for (const c of f.calls) {
      if (!callers.has(c)) callers.set(c, []);
      callers.get(c).push(f.id);
    }
  }
  const queue = out
    .filter((f) => f.writes_state.length > 0 || f.mutated_params.length > 0 || f.classes.length > 0
      || f.external.length > 0)
    .map((f) => f.id);
  for (const id of queue) mayChange.add(id);
  for (let i = 0; i < queue.length; i++) {
    for (const c of callers.get(queue[i]) ?? []) {
      if (!mayChange.has(c)) {
        mayChange.add(c);
        queue.push(c);
      }
    }
  }
}
const nodeById = new Map(functions.map((entry, i) => [out[i].id, entry.node]));
// `each`: a callback of a standard method, whose result is followed there.
const letsOut = (fn, how) => !nodeById.has(fn) || mayChange.has(fn)
  || (how !== "each" && !returnsPrimitive(nodeById.get(fn)));
for (const f of out) {
  for (const [state, fn, how] of f.handed_state) {
    if (letsOut(fn, how) && !f.writes_state.includes(state)) {
      f.writes_state.push(state);
      f.writes_state.sort();
    }
  }
  delete f.handed_state;
}
const changed = new Set();
for (const f of out) for (const s of f.writes_state) changed.add(s);
const runsAt = {};
for (const sf of program.getSourceFiles()) {
  if (!isProjectFile(sf)) continue;
  topLevelWrites(sf, changed);
  const line = runsAtImport(sf);
  if (line !== undefined) runsAt[relOf(sf)] = line;
}
// After the module-level walk, which adds the namespaces it hands on.
wholesaleStates(changed);
changedHolders(changed);
for (const f of out) f.reads_changing_state = f.reads_state.filter((s) => changed.has(s));
out.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.line - b.line));

process.stdout.write(JSON.stringify({
  facts: {
    python: "",
    modules: files,
    runs_at_import: runsAt,
    functions: out,
    // Python's table of what class bodies hold (`Facts::class_values` in
    // src/partial/mod.rs): nothing is judged by it here, but facts without
    // it are refused.
    class_values: {},
    errors,
  },
  node: process.versions.node,
  positions,
}) + "\n");
