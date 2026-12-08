// rustport TypeScript frontend: reads every .ts file under one source folder
// with the TypeScript compiler (type checker included) and writes the
// intermediate representation (docs/ir.md, src/ir.rs) to stdout as one JSON
// document followed by a newline.
//
// usage: node extract.mjs <source folder>
//
// It reads nothing outside that folder except the compiler's own library
// files: the compiler host refuses every other path. Exit codes: 0 written,
// 1 the sources have syntax errors, 2 usage or I/O errors.

import { lstatSync, readdirSync } from "node:fs";
import path from "node:path";
import ts from "typescript";

const SCHEMA_VERSION = 1;
const EXCERPT_CHARS = 120;
const MAX_TYPE_DEPTH = 24;

/** Methods that change the array, map or set they are called on. */
const MUTATING_METHODS = new Set([
  "push", "pop", "shift", "unshift", "splice", "sort", "reverse", "fill", "copyWithin",
  "set", "delete", "clear", "add",
]);

/** Runtime modules whose synchronous calls throw on failure. */
const THROWING_MODULES = new Set(["node:fs", "fs"]);

function fail(message) {
  process.stderr.write(`extract: ${message}\n`);
  process.exit(2);
}

const args = process.argv.slice(2);
if (args.length !== 1) fail("usage: node extract.mjs <source folder>");
const root = path.resolve(args[0]);
let rootStat;
try {
  rootStat = lstatSync(root);
} catch (err) {
  fail(`cannot read ${args[0]}: ${err.code ?? err.message}`);
}
if (!rootStat.isDirectory()) fail(`not a folder: ${args[0]}`);

const unsupported = [];

/** Every .ts file under the folder, sorted, as "/"-separated relative paths. */
function listFiles(dir, prefix) {
  const files = [];
  for (const name of readdirSync(dir).sort()) {
    if (name.startsWith(".") || name === "node_modules") continue;
    const full = path.join(dir, name);
    const stat = lstatSync(full);
    const rel = prefix + name;
    if (stat.isSymbolicLink()) fail(`links are not supported: ${rel}`);
    if (stat.isDirectory()) {
      files.push(...listFiles(full, rel + "/"));
    } else if (name.endsWith(".d.ts")) {
      unsupported.push({ file: rel, line: 1, column: 1, construct: "declaration file", excerpt: "" });
    } else if (name.endsWith(".ts")) {
      files.push(rel);
    } else if (/\.(m|c)?[jt]sx?$/.test(name)) {
      unsupported.push({ file: rel, line: 1, column: 1, construct: "non-.ts script", excerpt: "" });
    }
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
    process.stderr.write(`extract: ${where}${ts.flattenDiagnosticMessageText(d.messageText, "\n")}\n`);
  }
  process.exit(1);
}

function relOf(sourceFile) {
  return path.relative(root, sourceFile.fileName).split(path.sep).join("/");
}

const isProjectFile = (sf) => sf !== undefined && !sf.isDeclarationFile && inside(sf.fileName, root);
const isLibFile = (sf) => sf !== undefined && inside(sf.fileName, libDir);

function spanOf(node) {
  const sf = node.getSourceFile();
  const start = sf.getLineAndCharacterOfPosition(node.getStart(sf));
  const end = sf.getLineAndCharacterOfPosition(node.getEnd());
  return { line: start.line + 1, column: start.character + 1, end_line: end.line + 1 };
}

const snippetOf = (node) => ({ span: spanOf(node), source: node.getText(node.getSourceFile()) });

function markUnsupported(node, construct) {
  const span = spanOf(node);
  const firstLine = node.getText(node.getSourceFile()).split("\n")[0];
  unsupported.push({
    file: relOf(node.getSourceFile()),
    line: span.line,
    column: span.column,
    construct,
    excerpt: [...firstLine].slice(0, EXCERPT_CHARS).join(""),
  });
}

const hasModifier = (node, kind) => (ts.canHaveModifiers(node) ? ts.getModifiers(node) ?? [] : []).some((m) => m.kind === kind);
const isExported = (node) => hasModifier(node, ts.SyntaxKind.ExportKeyword);
const plainName = (name) => (ts.isPrivateIdentifier(name) ? name.text.slice(1) : name.getText());

function typeOfSymbol(symbol, at) {
  if (typeof checker.getTypeOfSymbol === "function") return checker.getTypeOfSymbol(symbol);
  return checker.getTypeOfSymbolAtLocation(symbol, at);
}

// ---------------------------------------------------------------- types

function declarationOf(symbol) {
  return symbol?.declarations?.[0];
}

function literalValue(type) {
  if (type.flags & ts.TypeFlags.BooleanLiteral) return checker.typeToString(type) === "true";
  return type.value;
}

/** The IR type of a checker type. `expandAlias`, the symbol of the alias
 * being declared, keeps its own definition from collapsing into a reference
 * to itself. */
function convert(type, depth = 0, expandAlias = undefined) {
  if (depth > MAX_TYPE_DEPTH) return { kind: "other", text: checker.typeToString(type) };
  const next = (t) => convert(t, depth + 1);
  const alias = type.aliasSymbol;
  if (alias && alias !== expandAlias) {
    const decl = declarationOf(alias);
    if (decl && isProjectFile(decl.getSourceFile())) {
      return {
        kind: "named",
        name: alias.name,
        file: relOf(decl.getSourceFile()),
        args: (type.aliasTypeArguments ?? []).map(next),
      };
    }
    if (alias.name === "Record" && decl && isLibFile(decl.getSourceFile()) && type.aliasTypeArguments?.length === 2) {
      const [key, value] = type.aliasTypeArguments;
      return { kind: "record", key: next(key), value: next(value) };
    }
  }
  const f = type.flags;
  if (f & ts.TypeFlags.Any) return { kind: "any" };
  if (f & ts.TypeFlags.Unknown) return { kind: "unknown" };
  if (f & ts.TypeFlags.Never) return { kind: "never" };
  if (f & ts.TypeFlags.Void) return { kind: "void" };
  if (f & ts.TypeFlags.Undefined) return { kind: "undefined" };
  if (f & ts.TypeFlags.Null) return { kind: "null" };
  if (f & ts.TypeFlags.Boolean) return { kind: "boolean" };
  if (f & (ts.TypeFlags.StringLiteral | ts.TypeFlags.NumberLiteral | ts.TypeFlags.BooleanLiteral)) {
    return { kind: "literal", value: literalValue(type) };
  }
  if (f & ts.TypeFlags.String) return { kind: "string" };
  if (f & ts.TypeFlags.Number) return { kind: "number" };
  if (f & ts.TypeFlags.BigInt) return { kind: "bigint" };
  if (f & ts.TypeFlags.TypeParameter) return { kind: "type_param", name: type.symbol?.name ?? checker.typeToString(type) };
  if (type.isUnion()) return { kind: "union", types: unionMembers(type.types, next) };
  if (type.isIntersection()) return { kind: "intersection", types: type.types.map(next) };
  if (f & ts.TypeFlags.Object) return convertObject(type, depth, next);
  return { kind: "other", text: checker.typeToString(type) };
}

/** Union members, with `true | false` folded back into `boolean`. */
function unionMembers(types, next) {
  const isTrue = (t) => t.flags & ts.TypeFlags.BooleanLiteral && checker.typeToString(t) === "true";
  const isFalse = (t) => t.flags & ts.TypeFlags.BooleanLiteral && checker.typeToString(t) === "false";
  const both = types.some(isTrue) && types.some(isFalse);
  const out = [];
  let booleanAdded = false;
  for (const t of types) {
    if (both && (isTrue(t) || isFalse(t))) {
      if (!booleanAdded) out.push({ kind: "boolean" });
      booleanAdded = true;
    } else {
      out.push(next(t));
    }
  }
  return out;
}

function convertObject(type, depth, next) {
  if (checker.isArrayType(type)) return { kind: "array", element: next(checker.getTypeArguments(type)[0]) };
  if (checker.isTupleType(type)) return { kind: "tuple", elements: checker.getTypeArguments(type).map(next) };
  const symbol = type.symbol;
  const decl = declarationOf(symbol);
  const typeArgs = type.objectFlags & ts.ObjectFlags.Reference ? checker.getTypeArguments(type) : [];
  if (decl && isProjectFile(decl.getSourceFile()) && (ts.isClassDeclaration(decl) || ts.isInterfaceDeclaration(decl))) {
    return { kind: "named", name: symbol.name, file: relOf(decl.getSourceFile()), args: typeArgs.map(next) };
  }
  if (decl && isLibFile(decl.getSourceFile())) {
    switch (symbol.name) {
      case "Map":
      case "ReadonlyMap":
        return { kind: "map", key: next(typeArgs[0]), value: next(typeArgs[1]) };
      case "Set":
      case "ReadonlySet":
        return { kind: "set", element: next(typeArgs[0]) };
      case "RegExp":
        return { kind: "regexp" };
      case "Error":
        return { kind: "error" };
      case "Generator":
      case "IterableIterator":
      case "Iterator":
      case "MapIterator":
      case "SetIterator":
      case "ArrayIterator":
        return { kind: "generator", element: next(typeArgs[0]) };
      default:
        break;
    }
  }
  const calls = checker.getSignaturesOfType(type, ts.SignatureKind.Call);
  const props = checker.getPropertiesOfType(type);
  if (calls.length === 1 && props.length === 0) return convertSignature(calls[0], depth);
  // Other library classes and interfaces (Date, Promise, ...); library
  // mapped types (Pick, Omit, Partial) are plain objects below.
  if (decl && isLibFile(decl.getSourceFile()) && (ts.isInterfaceDeclaration(decl) || ts.isClassDeclaration(decl))) {
    return { kind: "other", text: checker.typeToString(type) };
  }
  if (calls.length > 0 || checker.getSignaturesOfType(type, ts.SignatureKind.Construct).length > 0) {
    return { kind: "other", text: checker.typeToString(type) };
  }
  return { kind: "object", fields: inDeclarationOrder(props).map((p) => fieldOf(p, decl, depth)) };
}

/** Properties of a mapped type (`Pick<T, "b" | "a">`) come in key order;
 * when every property points at a declaration in one file, they are put back
 * in declaration order, the order the source type lists them. */
function inDeclarationOrder(props) {
  const decls = props.map((p) => p.valueDeclaration ?? declarationOf(p));
  if (decls.some((d) => d === undefined)) return props;
  const file = decls[0]?.getSourceFile();
  if (decls.some((d) => d.getSourceFile() !== file)) return props;
  return props
    .map((p, i) => [p, decls[i].pos])
    .sort((a, b) => a[1] - b[1])
    .map(([p]) => p);
}

function convertSignature(signature, depth) {
  const params = signature.parameters.map((symbol, i) => {
    const decl = symbol.valueDeclaration;
    const optional = decl !== undefined && ts.isParameter(decl) && decl.questionToken !== undefined;
    let ty = convert(typeOfSymbol(symbol, decl ?? signature.declaration), depth + 1);
    if (optional) ty = withoutUndefined(ty);
    return {
      name: symbol.name,
      ty,
      optional,
      rest: decl !== undefined && ts.isParameter(decl) && decl.dotDotDotToken !== undefined,
      default: null,
      pattern: null,
      mutated: false,
    };
  });
  return { kind: "function", params, returns: convert(checker.getReturnTypeOfSignature(signature), depth + 1) };
}

/** The IR type of a written type annotation. Unions are split by the
 * annotation, so `Transaction | null` keeps the alias name instead of the
 * checker's flattened member list. */
function convertNode(node, expandAlias = undefined) {
  if (ts.isParenthesizedTypeNode(node)) return convertNode(node.type, expandAlias);
  if (ts.isUnionTypeNode(node)) {
    const types = [];
    let hasTrue = false;
    let hasFalse = false;
    for (const member of node.types) {
      const ty = convertNode(member);
      if (ty.kind === "literal" && ty.value === true) hasTrue = true;
      if (ty.kind === "literal" && ty.value === false) hasFalse = true;
      if (ty.kind === "union") types.push(...ty.types);
      else types.push(ty);
    }
    if (hasTrue && hasFalse) {
      const rest = types.filter((t) => !(t.kind === "literal" && typeof t.value === "boolean"));
      return rest.length === 0 ? { kind: "boolean" } : { kind: "union", types: [...rest, { kind: "boolean" }] };
    }
    return { kind: "union", types };
  }
  if (ts.isIntersectionTypeNode(node)) return { kind: "intersection", types: node.types.map((t) => convertNode(t)) };
  return convert(checker.getTypeFromTypeNode(node), 0, expandAlias);
}

/** The annotation's type when there is one, the checker's otherwise. */
function annotated(typeNode, fallback) {
  return typeNode ? convertNode(typeNode) : convert(fallback());
}

function withoutUndefined(ty) {
  if (ty.kind !== "union") return ty;
  const types = ty.types.filter((t) => t.kind !== "undefined");
  return types.length === 1 ? types[0] : { kind: "union", types };
}

function fieldOf(symbol, at, depth = 0) {
  const decl = symbol.valueDeclaration ?? declarationOf(symbol);
  const optional = (symbol.flags & ts.SymbolFlags.Optional) !== 0;
  const typeNode = decl && (ts.isPropertySignature(decl) || ts.isPropertyDeclaration(decl)) ? decl.type : undefined;
  let ty = typeNode ? convertNode(typeNode) : convert(typeOfSymbol(symbol, decl ?? at), depth + 1);
  if (optional) ty = withoutUndefined(ty);
  const readonly = decl !== undefined && hasModifier(decl, ts.SyntaxKind.ReadonlyKeyword);
  return { name: symbol.name, ty, optional, readonly };
}

// ------------------------------------------------------------ functions

/** Every function-like unit (functions, arrow constants, methods,
 * constructors) by its declaration node, for the throw and mutation passes. */
const units = new Map();

function rootOf(expr) {
  let e = expr;
  for (;;) {
    if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) e = e.expression;
    else if (ts.isCallExpression(e)) e = e.expression;
    else if (ts.isNonNullExpression(e) || ts.isParenthesizedExpression(e) || ts.isAsExpression(e)) e = e.expression;
    else break;
  }
  return e;
}

const ASSIGNMENTS = new Set([
  ts.SyntaxKind.EqualsToken, ts.SyntaxKind.PlusEqualsToken, ts.SyntaxKind.MinusEqualsToken,
  ts.SyntaxKind.AsteriskEqualsToken, ts.SyntaxKind.SlashEqualsToken, ts.SyntaxKind.PercentEqualsToken,
  ts.SyntaxKind.AsteriskAsteriskEqualsToken, ts.SyntaxKind.AmpersandEqualsToken, ts.SyntaxKind.BarEqualsToken,
  ts.SyntaxKind.CaretEqualsToken, ts.SyntaxKind.LessThanLessThanEqualsToken,
  ts.SyntaxKind.GreaterThanGreaterThanEqualsToken, ts.SyntaxKind.GreaterThanGreaterThanGreaterThanEqualsToken,
  ts.SyntaxKind.BarBarEqualsToken, ts.SyntaxKind.AmpersandAmpersandEqualsToken,
  ts.SyntaxKind.QuestionQuestionEqualsToken,
]);

function resolvedDeclaration(call) {
  const decl = checker.getResolvedSignature(call)?.declaration;
  if (decl && units.has(decl)) return decl;
  if (ts.isNewExpression(call)) {
    const cls = declarationOf(checker.getSymbolAtLocation(call.expression));
    const ctor = cls && ts.isClassDeclaration(cls) ? cls.members.find(ts.isConstructorDeclaration) : undefined;
    if (ctor && units.has(ctor)) return ctor;
  }
  return undefined;
}

/** `JSON.parse(...)`, or a `...Sync` function of a runtime module that
 * throws on failure (`readFileSync` imported from `node:fs`, or called as
 * `fs.readFileSync` on its default or namespace import). */
function isThrowingRuntimeCall(call) {
  const callee = call.expression;
  if (ts.isPropertyAccessExpression(callee) && callee.name.text === "parse" && ts.isIdentifier(callee.expression)
    && callee.expression.text === "JSON") return true;
  const onModule = ts.isPropertyAccessExpression(callee);
  const local = onModule ? callee.expression : callee;
  if (!ts.isIdentifier(local)) return false;
  const decl = declarationOf(checker.getSymbolAtLocation(local));
  if (!decl) return false;
  let importDecl = decl.parent;
  while (importDecl && !ts.isImportDeclaration(importDecl)) importDecl = importDecl.parent;
  if (!importDecl) return false;
  let name;
  if (onModule) name = callee.name.text;
  else if (ts.isImportSpecifier(decl)) name = (decl.propertyName ?? decl.name).text;
  else return false;
  return THROWING_MODULES.has(importDecl.moduleSpecifier.text) && name.endsWith("Sync");
}

/** What a unit does directly: throws not caught inside, calls, and
 * changes to `this` and to its parameters. */
function scanUnit(body, params) {
  const facts = { throws: false, callees: new Set(), thisMutated: false, thisCallees: new Set(), mutated: new Set(), paramCallees: new Map() };
  const paramSymbols = new Map(params.map((p) => [checker.getSymbolAtLocation(p.name), p.name.text]));
  const owner = (expr) => {
    const r = rootOf(expr);
    if (r.kind === ts.SyntaxKind.ThisKeyword) return "this";
    if (ts.isIdentifier(r)) return paramSymbols.get(checker.getSymbolAtLocation(r));
    return undefined;
  };
  const changed = (who) => {
    if (who === "this") facts.thisMutated = true;
    else if (who !== undefined) facts.mutated.add(who);
  };
  const visit = (node, caught) => {
    if (ts.isThrowStatement(node) && !caught) facts.throws = true;
    if (ts.isTryStatement(node)) {
      visit(node.tryBlock, caught || node.catchClause !== undefined);
      if (node.catchClause) visit(node.catchClause.block, caught);
      if (node.finallyBlock) visit(node.finallyBlock, caught);
      return;
    }
    if (ts.isBinaryExpression(node) && ASSIGNMENTS.has(node.operatorToken.kind)) {
      if (!ts.isIdentifier(node.left)) changed(owner(node.left));
    }
    if ((ts.isPrefixUnaryExpression(node) || ts.isPostfixUnaryExpression(node))
      && (node.operator === ts.SyntaxKind.PlusPlusToken || node.operator === ts.SyntaxKind.MinusMinusToken)
      && !ts.isIdentifier(node.operand)) {
      changed(owner(node.operand));
    }
    if (ts.isDeleteExpression(node)) changed(owner(node.expression));
    if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
      const decl = resolvedDeclaration(node);
      if (decl !== undefined) {
        if (!caught) facts.callees.add(decl);
        if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)) {
          const who = owner(node.expression.expression);
          if (who === "this") facts.thisCallees.add(decl);
          else if (who !== undefined) {
            if (!facts.paramCallees.has(who)) facts.paramCallees.set(who, new Set());
            facts.paramCallees.get(who).add(decl);
          }
        }
      } else if (ts.isCallExpression(node)) {
        if (!caught && isThrowingRuntimeCall(node)) facts.throws = true;
        if (ts.isPropertyAccessExpression(node.expression) && MUTATING_METHODS.has(node.expression.name.text)) {
          changed(owner(node.expression.expression));
        }
      }
    }
    ts.forEachChild(node, (child) => visit(child, caught));
  };
  if (body) visit(body, false);
  return facts;
}

function paramOf(param, index) {
  const optional = param.questionToken !== undefined;
  let ty = annotated(param.type, () => checker.getTypeAtLocation(param));
  if (optional) ty = withoutUndefined(ty);
  const named = ts.isIdentifier(param.name);
  return {
    name: named ? param.name.text : `arg${index}`,
    ty,
    optional,
    rest: param.dotDotDotToken !== undefined,
    default: param.initializer ? param.initializer.getText() : null,
    pattern: named ? null : param.name.getText(),
    mutated: false,
  };
}

/** A function, arrow function, method or constructor. `outer` is the node
 * whose text is the snippet (the whole `const` statement of an arrow). */
function functionOf(node, name, exported, outer, asItem = false) {
  if (hasModifier(node, ts.SyntaxKind.AsyncKeyword)) markUnsupported(node, "async function");
  const signature = checker.getSignatureFromDeclaration(node);
  let returns;
  if (ts.isConstructorDeclaration(node) || signature === undefined) returns = { kind: "void" };
  else if (node.type && !ts.isTypePredicateNode(node.type)) returns = convertNode(node.type);
  else returns = convert(checker.getReturnTypeOfSignature(signature));
  // The fixpoint below updates this object, so an item is this object too.
  const fn = {
    ...(asItem ? { item: "function" } : {}),
    name,
    exported,
    type_params: (node.typeParameters ?? []).map((t) => t.name.text),
    params: node.parameters.map(paramOf),
    returns,
    generator: node.asteriskToken !== undefined,
    is_async: hasModifier(node, ts.SyntaxKind.AsyncKeyword),
    arrow: ts.isArrowFunction(node) || ts.isFunctionExpression(node),
    throws: false,
    snippet: snippetOf(outer ?? node),
  };
  for (const p of node.parameters) {
    if (ts.isParameterPropertyDeclaration?.(p, node) || (ts.isConstructorDeclaration(node) && ts.getModifiers(p)?.length)) {
      markUnsupported(p, "constructor parameter property");
    }
  }
  units.set(node, { fn, facts: scanUnit(node.body, node.parameters.filter((p) => ts.isIdentifier(p.name))), method: null });
  return fn;
}

// ---------------------------------------------------------------- items

function aliasItem(node) {
  const symbol = checker.getSymbolAtLocation(node.name);
  return {
    item: "type_alias",
    name: node.name.text,
    exported: isExported(node),
    type_params: (node.typeParameters ?? []).map((t) => t.name.text),
    ty: convertNode(node.type, symbol),
    snippet: snippetOf(node),
  };
}

function interfaceItem(node) {
  for (const member of node.members) {
    if (!ts.isPropertySignature(member)) markUnsupported(member, "interface member other than a property");
  }
  const symbol = checker.getSymbolAtLocation(node.name);
  const type = checker.getDeclaredTypeOfSymbol(symbol);
  return {
    item: "interface",
    name: node.name.text,
    exported: isExported(node),
    type_params: (node.typeParameters ?? []).map((t) => t.name.text),
    fields: checker.getPropertiesOfType(type).map((p) => fieldOf(p, node)),
    snippet: snippetOf(node),
  };
}

function errorChain(node) {
  const symbol = checker.getSymbolAtLocation(node.name);
  let type = checker.getDeclaredTypeOfSymbol(symbol);
  const chain = [node.name.text];
  for (let i = 0; i < 32; i++) {
    const base = checker.getBaseTypes(type)?.[0];
    if (base === undefined) return [];
    const decl = declarationOf(base.symbol);
    if (base.symbol?.name === "Error" && decl && isLibFile(decl.getSourceFile())) return [...chain, "Error"];
    if (!decl || !isProjectFile(decl.getSourceFile()) || !ts.isClassDeclaration(decl)) return [];
    chain.push(base.symbol.name);
    type = base;
  }
  return [];
}

function classItem(node) {
  const extendsClause = node.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword);
  const fields = [];
  let constructor = null;
  const methods = [];
  for (const member of node.members) {
    if (ts.isPropertyDeclaration(member)) {
      const optional = member.questionToken !== undefined;
      let ty = convert(checker.getTypeAtLocation(member));
      if (optional) ty = withoutUndefined(ty);
      fields.push({
        name: plainName(member.name),
        ty,
        optional,
        readonly: hasModifier(member, ts.SyntaxKind.ReadonlyKeyword),
        is_static: hasModifier(member, ts.SyntaxKind.StaticKeyword),
        private: ts.isPrivateIdentifier(member.name) || hasModifier(member, ts.SyntaxKind.PrivateKeyword),
        initializer: member.initializer ? member.initializer.getText() : null,
      });
    } else if (ts.isConstructorDeclaration(member) && member.body) {
      constructor = functionOf(member, "constructor", false);
    } else if (ts.isMethodDeclaration(member) && member.body) {
      const fn = functionOf(member, plainName(member.name), false);
      const method = {
        function: fn,
        is_static: hasModifier(member, ts.SyntaxKind.StaticKeyword),
        private: ts.isPrivateIdentifier(member.name) || hasModifier(member, ts.SyntaxKind.PrivateKeyword),
        mutates_this: false,
      };
      units.get(member).method = method;
      methods.push(method);
    } else if (!ts.isSemicolonClassElement(member) && !(ts.isMethodDeclaration(member) || ts.isConstructorDeclaration(member))) {
      markUnsupported(member, ts.isGetAccessor(member) || ts.isSetAccessor(member) ? "accessor" : "class member");
    } else if (!member.body && !ts.isSemicolonClassElement(member)) {
      markUnsupported(member, "overload signature");
    }
  }
  return {
    item: "class",
    name: node.name?.text ?? "default",
    exported: isExported(node),
    type_params: (node.typeParameters ?? []).map((t) => t.name.text),
    extends: extendsClause ? convert(checker.getTypeAtLocation(extendsClause.types[0])) : null,
    error_chain: errorChain(node),
    fields,
    constructor,
    methods,
    snippet: snippetOf(node),
  };
}

function constItem(statement, decl) {
  const init = decl.initializer;
  let literal = null;
  if (init) {
    if (ts.isStringLiteral(init) || ts.isNoSubstitutionTemplateLiteral(init)) literal = init.text;
    else if (ts.isNumericLiteral(init)) literal = Number(init.text);
    else if (ts.isPrefixUnaryExpression(init) && init.operator === ts.SyntaxKind.MinusToken && ts.isNumericLiteral(init.operand)) literal = -Number(init.operand.text);
    else if (init.kind === ts.SyntaxKind.TrueKeyword) literal = true;
    else if (init.kind === ts.SyntaxKind.FalseKeyword) literal = false;
  }
  return {
    item: "const",
    name: decl.name.text,
    exported: isExported(statement),
    ty: convert(checker.getTypeAtLocation(decl.name)),
    literal,
    snippet: snippetOf(statement),
  };
}

function importOf(node, fromFile) {
  const from = node.moduleSpecifier.text;
  let file = null;
  if (from.startsWith(".")) {
    const target = path.resolve(path.dirname(path.join(root, fromFile)), from);
    if (!inside(target, root)) {
      markUnsupported(node, "import from outside the source folder");
    } else {
      file = path.relative(root, target).split(path.sep).join("/");
      if (!files.includes(file)) markUnsupported(node, "import of a file that is not a .ts source");
    }
  } else if (!from.startsWith("node:")) {
    markUnsupported(node, "import from a package");
  }
  const clause = node.importClause;
  const typeOnly = clause?.isTypeOnly ?? false;
  const names = [];
  if (clause?.name) names.push({ name: "default", alias: clause.name.text, type_only: typeOnly });
  const bindings = clause?.namedBindings;
  if (bindings && ts.isNamespaceImport(bindings)) names.push({ name: "*", alias: bindings.name.text, type_only: typeOnly });
  if (bindings && ts.isNamedImports(bindings)) {
    for (const el of bindings.elements) {
      names.push({ name: (el.propertyName ?? el.name).text, alias: el.name.text, type_only: typeOnly || el.isTypeOnly });
    }
  }
  return { from, file, names };
}

function moduleOf(rel) {
  const sf = program.getSourceFile(path.join(root, rel));
  const module = { file: rel, imports: [], items: [], statements: [] };
  for (const statement of sf.statements) {
    if (ts.isImportDeclaration(statement)) {
      module.imports.push(importOf(statement, rel));
    } else if (ts.isTypeAliasDeclaration(statement)) {
      module.items.push(aliasItem(statement));
    } else if (ts.isInterfaceDeclaration(statement)) {
      module.items.push(interfaceItem(statement));
    } else if (ts.isClassDeclaration(statement)) {
      if (hasModifier(statement, ts.SyntaxKind.DefaultKeyword)) markUnsupported(statement, "export default");
      if (hasModifier(statement, ts.SyntaxKind.AbstractKeyword)) markUnsupported(statement, "abstract class");
      module.items.push(classItem(statement));
    } else if (ts.isFunctionDeclaration(statement)) {
      if (!statement.body) {
        markUnsupported(statement, "overload signature");
        continue;
      }
      if (hasModifier(statement, ts.SyntaxKind.DefaultKeyword)) markUnsupported(statement, "export default");
      module.items.push(functionOf(statement, statement.name.text, isExported(statement), undefined, true));
    } else if (ts.isVariableStatement(statement)) {
      const isConst = (statement.declarationList.flags & ts.NodeFlags.Const) !== 0;
      for (const decl of statement.declarationList.declarations) {
        if (!isConst) {
          markUnsupported(statement, "top-level let or var");
        } else if (!ts.isIdentifier(decl.name)) {
          markUnsupported(statement, "top-level destructuring");
        } else if (decl.initializer && (ts.isArrowFunction(decl.initializer) || ts.isFunctionExpression(decl.initializer))) {
          module.items.push(functionOf(decl.initializer, decl.name.text, isExported(statement), statement, true));
        } else {
          module.items.push(constItem(statement, decl));
        }
      }
    } else if (ts.isEnumDeclaration(statement)) {
      markUnsupported(statement, "enum");
    } else if (ts.isModuleDeclaration(statement)) {
      markUnsupported(statement, "namespace");
    } else if (ts.isExportAssignment(statement)) {
      markUnsupported(statement, "export default");
    } else if (ts.isExportDeclaration(statement)) {
      if (statement.moduleSpecifier) markUnsupported(statement, "re-export");
      else markUnsupported(statement, "export list");
    } else if (ts.isImportEqualsDeclaration(statement)) {
      markUnsupported(statement, "import = require");
    } else {
      module.statements.push(snippetOf(statement));
    }
  }
  return module;
}

const modules = files.map(moduleOf);

// Uncaught throws, and changes to `this` or parameters, flow up through
// calls until nothing changes.
for (let changed = true; changed;) {
  changed = false;
  for (const { fn, facts, method } of units.values()) {
    if (!fn.throws && (facts.throws || [...facts.callees].some((d) => units.get(d).fn.throws))) {
      fn.throws = true;
      changed = true;
    }
    if (method && !method.is_static && !method.mutates_this
      && (facts.thisMutated || [...facts.thisCallees].some((d) => units.get(d).method?.mutates_this))) {
      method.mutates_this = true;
      changed = true;
    }
    for (const param of fn.params) {
      const callees = facts.paramCallees.get(param.name) ?? new Set();
      if (!param.mutated && (facts.mutated.has(param.name) || [...callees].some((d) => units.get(d).method?.mutates_this))) {
        param.mutated = true;
        changed = true;
      }
    }
  }
}

unsupported.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.line - b.line || a.column - b.column));
const out = {
  schema_version: SCHEMA_VERSION,
  lang: "typescript",
  frontend: `typescript ${ts.version}`,
  modules,
  unsupported,
};
process.stdout.write(JSON.stringify(out) + "\n");
