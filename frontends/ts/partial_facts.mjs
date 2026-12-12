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
const stateIds = new Map(); // module-level variable declaration -> { id, mutable }
const functions = []; // { id, node, sf, owner, name, arrow }

function isMutableContainer(init) {
  if (init === undefined) return false;
  let e = init;
  while (ts.isAsExpression(e) || ts.isSatisfiesExpression(e) || ts.isParenthesizedExpression(e) || ts.isTypeAssertionExpression(e)) {
    e = e.expression;
  }
  return ts.isObjectLiteralExpression(e) || ts.isArrayLiteralExpression(e) || ts.isNewExpression(e);
}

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
        if (!ts.isIdentifier(d.name)) {
          for (const e of bindingNames(d.name)) stateIds.set(e, { id: `${file}:${e.name.text}`, mutable: !isConst });
          continue;
        }
        const init = d.initializer;
        if (isConst && init && (ts.isArrowFunction(init) || ts.isFunctionExpression(init))) {
          const id = `${file}:${d.name.text}`;
          functionIds.set(d, id);
          functionIds.set(init, id);
          functions.push({ id, node: init, sf, owner: null, name: d.name.text, arrow: true, declaration: d });
        } else if (!isConst || isMutableContainer(init)) {
          stateIds.set(d, { id: `${file}:${d.name.text}`, mutable: !isConst });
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
  if (stateIds.has(decl)) return { kind: "state", ...stateIds.get(decl) };
  if (ts.isParameter(decl)) return { kind: "param", decl };
  return { kind: "local" };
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
        else if (k.kind === "state") readsState.add(k.id);
        else if (k.kind === "global") {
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
