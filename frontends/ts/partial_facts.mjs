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

/** Whether calls through what `init` makes may change it or run code it
 * holds: anything but a primitive or a regular expression without the `g`
 * or `y` flag (only those keep `lastIndex` between calls). A call of a
 * standard Array, Map, Set, String or Object method through it does not
 * count (`calledThrough`), so an array or table is opaque in name only.
 * Not by the checker's type: asking it for the type of module bindings
 * walks the module's control flow, n times n for n bindings. */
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
  return !isPrimitiveLiteral(e);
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

/** The symbol an identifier stands for, imports followed to what they name. */
function resolved(identifier) {
  let symbol = checker.getSymbolAtLocation(identifier);
  if (symbol && symbol.flags & ts.SymbolFlags.Alias) {
    try {
      symbol = checker.getAliasedSymbol(symbol);
    } catch {
      return undefined;
    }
  }
  return symbol;
}

/** The outside module an imported name comes from (`fs` for `node:fs`), or undefined. */
function importedModule(identifier) {
  const symbol = checker.getSymbolAtLocation(identifier);
  if (!symbol || !(symbol.flags & ts.SymbolFlags.Alias)) return undefined;
  let decl = symbol.declarations?.[0];
  while (decl && !ts.isImportDeclaration(decl) && !ts.isImportEqualsDeclaration(decl)) decl = decl.parent;
  if (!decl) return undefined;
  const spec = ts.isImportDeclaration(decl) ? decl.moduleSpecifier
    : ts.isExternalModuleReference(decl.moduleReference) ? decl.moduleReference.expression : undefined;
  if (!spec || !ts.isStringLiteral(spec) || spec.text.startsWith(".")) return undefined;
  const bare = spec.text.replace(/^node:/, "");
  const parts = bare.split("/");
  return bare.startsWith("@") ? parts.slice(0, 2).join("/") : parts[0];
}

/** What an identifier in an expression refers to. */
function kindOf(identifier) {
  const outside = importedModule(identifier);
  if (outside !== undefined) return { kind: "external", name: outside };
  const symbol = resolved(identifier);
  const decl = symbol?.valueDeclaration ?? symbol?.declarations?.[0];
  if (!decl) return { kind: "global", name: identifier.text };
  const sf = decl.getSourceFile();
  if (!isProjectFile(sf)) return { kind: "global", name: identifier.text };
  if (functionIds.has(decl)) return { kind: "function", id: functionIds.get(decl) };
  if (classIds.has(decl)) return { kind: "class", id: classIds.get(decl) };
  if (stateIds.has(decl)) return { kind: "state", decl, ...stateIds.get(decl) };
  if (ts.isParameter(decl)) return { kind: "param", decl };
  const alias = aliasOf(decl);
  if (alias !== undefined) return { kind: "alias", name: alias };
  return { kind: "local" };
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

/** The globals a module binding's initializer names, as a function names
 * them (`Date`, `Date.now`), with those of the bindings it reads: its
 * readers name them too. Not inside a function it holds: that runs only
 * when called, and calling through such a binding (opaque by its type)
 * counts as changing it. Once per declaration. */
const initGlobalsMemo = new Map();
const directInitMemo = new Map();

/** The globals `decl`'s initializer names itself and the module bindings
 * it reads, once per declaration. */
function directInit(decl) {
  let info = directInitMemo.get(decl);
  if (info) return info;
  info = { globals: new Set(), deps: [] };
  directInitMemo.set(decl, info);
  const walk = (n) => {
    if (ts.isIdentifier(n)) {
      if (isNameOnly(n) || isTypePosition(n)) return;
      const k = kindOf(n);
      if (k.kind === "global" || k.kind === "alias") {
        const name = k.kind === "global" ? n.text : k.name;
        info.globals.add(name);
        const p = n.parent;
        if (!name.includes(".") && ts.isPropertyAccessExpression(p) && p.expression === n) info.globals.add(`${name}.${p.name.text}`);
      } else if (k.kind === "state" && k.decl !== decl) {
        info.deps.push(k.decl);
      }
      return;
    }
    if (ts.isTypeNode(n) && !ts.isExpressionWithTypeArguments(n)) return;
    if (isFunctionLike(n) || ts.isClassExpression(n)) return;
    ts.forEachChild(n, walk);
  };
  const init = stateIds.get(decl)?.init;
  if (init) walk(init);
  return info;
}

function initGlobals(decl) {
  const known = initGlobalsMemo.get(decl);
  if (known) return known;
  // Without recursion: a chain of n bindings, each reading the next one
  // declared after it, is n deep.
  const stack = [[decl, false]];
  const open = new Set();
  while (stack.length > 0) {
    const [d, done] = stack.pop();
    if (initGlobalsMemo.has(d)) continue;
    const info = directInit(d);
    if (!done) {
      open.add(d);
      stack.push([d, true]);
      for (const dep of info.deps) if (!initGlobalsMemo.has(dep) && !open.has(dep)) stack.push([dep, false]);
      continue;
    }
    const found = new Set(info.globals);
    for (const dep of info.deps) for (const g of initGlobalsMemo.get(dep) ?? []) found.add(g);
    initGlobalsMemo.set(d, found);
  }
  return initGlobalsMemo.get(decl);
}

/** Whether `identifier` is called or code is called through it (`log(..)`,
 * `re.test(..)`, `store.bump()`, `TABLE[0].run()`, `new make()`), but a
 * standard Array, Map, Set, String or Object method (`byName.get(k)`,
 * `NAMES.map(f)`): those run no code the value holds, and the ones that
 * change it are counted as writes (MUTATING_METHODS). The method's symbol
 * comes from the type at the call, inside one function. */
function calledThrough(identifier) {
  let e = identifier;
  for (;;) {
    const p = e.parent;
    if (!p) return false;
    if ((ts.isPropertyAccessExpression(p) || ts.isElementAccessExpression(p) || ts.isNonNullExpression(p)
      || ts.isParenthesizedExpression(p) || ts.isAsExpression(p) || ts.isSatisfiesExpression(p)) && p.expression === e) {
      e = p;
      continue;
    }
    const called = (ts.isCallExpression(p) || ts.isNewExpression(p) || ts.isTaggedTemplateExpression(p))
      && (ts.isTaggedTemplateExpression(p) ? p.tag : p.expression) === e;
    return called && !containerMethod(bare(e));
  }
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
  const owner = decl.parent;
  return owner !== undefined && ts.isInterfaceDeclaration(owner) && CONTAINER_INTERFACES.has(owner.name.text);
}

/** The identifier a property chain starts from (`a` of `a.b[c].d`), or undefined. */
function rootOf(expression) {
  let e = expression;
  for (;;) {
    if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e) || ts.isNonNullExpression(e)
      || ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isSatisfiesExpression(e)) {
      e = e.expression;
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
    stateIds.set(e, {
      id: `${file}:${e.name.text}`,
      mutable: !isConst,
      // A destructured name holds a part of what the initializer makes.
      opaque: e === d ? isOpaque(init) : true,
      init: d.initializer,
    });
  }
}

// ------------------------------------------------------------ one function

function factsOf(entry) {
  const { node, sf } = entry;
  const file = relOf(sf);
  const calls = new Set();
  const classes = new Set();
  const external = new Set();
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
  // A written chain's root: a parameter (changed in place) or module state.
  const written = (target) => {
    const r = rootOf(target);
    if (!r) return;
    const k = kindOf(r);
    if (k.kind === "param" && paramDecls.has(k.decl)) mutatedParams.add(k.decl.name.text);
    else if (k.kind === "state") writesState.add(k.id);
  };
  const assignedName = (target) => {
    let e = target;
    while (ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e)) e = e.expression;
    if (ts.isIdentifier(e)) {
      const k = kindOf(e);
      if (k.kind === "state") writesState.add(k.id);
    } else {
      written(e);
    }
  };
  const visit = (n, depth, ownThis) => {
    if (ts.isIdentifier(n)) {
      if (n.text === "arguments" && ownThis && !isNameOnly(n)) builtins.add("arguments");
      if (!isNameOnly(n) && !isTypePosition(n)) {
        const k = kindOf(n);
        if (k.kind === "function") calls.add(k.id);
        else if (k.kind === "class") classes.add(k.id);
        else if (k.kind === "external") external.add(k.name);
        else if (k.kind === "state") {
          readsState.add(k.id);
          // Its initializer's globals (`const NOW = Date.now()`; through
          // a property, `let m = Math` then `m.random` is `Math.random`); a
          // call through what it holds may change it (`nextId()`,
          // `re.test(s)`).
          const p = n.parent;
          const prop = ts.isPropertyAccessExpression(p) && p.expression === n ? p.name.text : undefined;
          for (const g of initGlobals(k.decl)) {
            builtins.add(g);
            if (prop !== undefined && !g.includes(".")) builtins.add(`${g}.${prop}`);
          }
          if (k.opaque && calledThrough(n)) writesState.add(k.id);
        } else if (k.kind === "alias") {
          // `out.log(..)` with `const out = console`: `console.log`.
          builtins.add(k.name);
          const p = n.parent;
          if (!k.name.includes(".") && ts.isPropertyAccessExpression(p) && p.expression === n) {
            builtins.add(`${k.name}.${p.name.text}`);
          }
        } else if (k.kind === "global") {
          builtins.add(n.text);
          const p = n.parent;
          if (QUALIFIED_GLOBALS.has(n.text) && ts.isPropertyAccessExpression(p) && p.expression === n) {
            builtins.add(`${n.text}.${p.name.text}`);
          }
        }
      }
      return;
    }
    if (n.kind === ts.SyntaxKind.ThisKeyword && ownThis) builtins.add("this");
    if (ts.isTypeNode(n) && !ts.isExpressionWithTypeArguments(n)) return;
    if (ts.isCallExpression(n) && n.expression.kind === ts.SyntaxKind.ImportKeyword) builtins.add("import()");
    if (ts.isMetaProperty(n)) builtins.add(n.getText(sf));
    if (ts.isBinaryExpression(n) && n.operatorToken.kind >= ts.SyntaxKind.FirstAssignment
      && n.operatorToken.kind <= ts.SyntaxKind.LastAssignment) assignedName(n.left);
    if ((ts.isPrefixUnaryExpression(n) || ts.isPostfixUnaryExpression(n))
      && (n.operator === ts.SyntaxKind.PlusPlusToken || n.operator === ts.SyntaxKind.MinusMinusToken)) assignedName(n.operand);
    if (ts.isDeleteExpression(n)) written(n.expression);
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
    external: [...external].sort(),
    builtins: [...builtins].sort(),
    reads_state: [...readsState].sort(),
    writes_state: [...writesState].sort(),
    mutated_params: [...mutatedParams].sort(),
    reads_changing_state: [],
    return_shapes: [],
  };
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
  const walk = (n) => {
    if (isFunctionLike(n) || ts.isClassDeclaration(n) || ts.isClassExpression(n)) return;
    if (ts.isBinaryExpression(n) && n.operatorToken.kind >= ts.SyntaxKind.FirstAssignment
      && n.operatorToken.kind <= ts.SyntaxKind.LastAssignment) note(n.left);
    if ((ts.isPrefixUnaryExpression(n) || ts.isPostfixUnaryExpression(n))
      && (n.operator === ts.SyntaxKind.PlusPlusToken || n.operator === ts.SyntaxKind.MinusMinusToken)) note(n.operand);
    if (ts.isDeleteExpression(n)) note(n.expression);
    if (ts.isCallExpression(n) && ts.isPropertyAccessExpression(n.expression) && MUTATING_METHODS.has(n.expression.name.text)) {
      note(n.expression.expression);
    }
    ts.forEachChild(n, walk);
  };
  for (const s of sf.statements) {
    if (!ts.isFunctionDeclaration(s) && !ts.isClassDeclaration(s)) walk(s);
  }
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
const changed = new Set();
for (const f of out) for (const s of f.writes_state) changed.add(s);
const runsAt = {};
for (const sf of program.getSourceFiles()) {
  if (!isProjectFile(sf)) continue;
  topLevelWrites(sf, changed);
  const line = runsAtImport(sf);
  if (line !== undefined) runsAt[relOf(sf)] = line;
}
for (const f of out) f.reads_changing_state = f.reads_state.filter((s) => changed.has(s));
out.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.line - b.line));

process.stdout.write(JSON.stringify({
  facts: {
    python: "",
    modules: files,
    runs_at_import: runsAt,
    functions: out,
    errors,
  },
  node: process.versions.node,
  positions,
}) + "\n");
