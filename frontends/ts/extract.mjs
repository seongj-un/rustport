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

import "./node_version.mjs";
import { lstatSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import ts from "typescript";
import { functionValues } from "./callbacks.mjs";
import { classObjects } from "./objects.mjs";

import { readsDates } from "./date_reads.mjs";
import { isPackage, nodeOnly, requiredBy } from "./node_only.mjs";
import { reachedUnits } from "./reach.mjs";
import { runOrder } from "./order.mjs";
import { sharedObjects } from "./shared_objects.mjs";
import { jsonParser, shownShapes, untypedValues } from "./json_shapes.mjs";
import { createdOrder } from "./key_order.mjs";
import { libraryCalls } from "./library_calls.mjs";
import { isAccess, keyOf, memberText, shortened, wrapped } from "./syntax.mjs";

const SCHEMA_VERSION = 2;
const MAX_TYPE_DEPTH = 24;
/** Types read again, over the whole project, inside types written out
 * before: two places that each hold the next type double the output at
 * every level. zod reads 44,016, the most of three public projects. */
const MAX_WRITTEN_AGAIN = 200_000;
/** Levels of JSON a type may take. The reader (serde_json) stops at 128 for
 * the whole document, of which a method's parameter is inside ten. */
const MAX_JSON_LEVELS = 110;

/** Methods that change the array, map or set they are called on. */
const MUTATING_METHODS = new Set([
  "push", "pop", "shift", "unshift", "splice", "sort", "reverse", "fill", "copyWithin",
  "set", "delete", "clear", "add",
]);

/** Those of them that take out what they are not given. */
const REMOVING_METHODS = new Set(["pop", "shift", "splice", "delete", "clear"]);

/** Runtime modules whose synchronous calls throw on failure. */
const PROMISING_MODULES = new Set(["node:fs/promises", "fs/promises"]);
const THROWING_MODULES = new Set(["node:fs", "fs", ...PROMISING_MODULES]);
/** The functions of `fs/promises` that the runtime has: awaited, they do what
 * their `Sync` forms do (issue #269), which is the name they are known by. */
const PROMISED = new Set(["readFile", "writeFile", "appendFile", "mkdir"]);
const promisedName = (name, promised) => (promised && PROMISED.has(name) ? `${name}Sync` : name);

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
const declarationFiles = [];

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
      declarationFiles.push(full);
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

// The types of the Node APIs the runtime has (issue #159). Nothing else of
// Node is known: the program's own `@types/node` need not be installed.
const nodeTypes = path.join(import.meta.dirname, "node.d.ts");

// Only the source folder, the compiler's library folder and `nodeTypes` are
// visible.
const libDir = path.dirname(ts.getDefaultLibFilePath(options));
const inside = (p, dir) => {
  const rel = path.relative(dir, path.resolve(p));
  return rel === "" || (!rel.startsWith("..") && !path.isAbsolute(rel));
};
const visible = (p) => inside(p, root) || inside(p, libDir) || path.resolve(p) === nodeTypes;
const host = ts.createCompilerHost(options, true);
const baseHost = { ...host };
host.fileExists = (p) => visible(p) && baseHost.fileExists(p);
host.readFile = (p) => (visible(p) ? baseHost.readFile(p) : undefined);
host.directoryExists = (p) => visible(p) && (baseHost.directoryExists?.(p) ?? false);
host.getDirectories = (p) => (visible(p) ? (baseHost.getDirectories?.(p) ?? []) : []);
host.realpath = (p) => p;
const getSourceFile = host.getSourceFile;
host.getSourceFile = (p, ...rest) => (visible(p) ? getSourceFile(p, ...rest) : undefined);

const projectFiles = files.map((f) => path.join(root, f));
// After the project's files: what they declare themselves goes first.
let program = ts.createProgram([...projectFiles, nodeTypes], options, host);
// The project brings declarations of Node of its own (`@types/node` in the
// source folder), which would stand beside these.
const DECLARES_NODE = /\bdeclare\s+(module\s+["'](node:)?(fs|process)["']|(var|let|const)\s+process\b)/;
if (program.getSourceFiles().some((f) => f.isDeclarationFile && !inside(f.fileName, libDir) && f.fileName !== nodeTypes
  && DECLARES_NODE.test(f.text))) {
  program = ts.createProgram(projectFiles, options, host);
}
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

const isInProject = new Map(); // asked for every member of a type
const isProjectFile = (sf) => {
  if (sf === undefined) return false;
  if (!isInProject.has(sf)) isInProject.set(sf, !sf.isDeclarationFile && inside(sf.fileName, root));
  return isInProject.get(sf);
};
const isLibFile = (sf) => sf !== undefined && inside(sf.fileName, libDir);
const isNodeFile = (sf) => sf !== undefined && sf.fileName === nodeTypes;

function spanOf(node) {
  const sf = node.getSourceFile();
  const start = sf.getLineAndCharacterOfPosition(node.getStart(sf));
  const end = sf.getLineAndCharacterOfPosition(node.getEnd());
  return { line: start.line + 1, column: start.character + 1, end_line: end.line + 1 };
}

/** What only Node can do, and the questions "was this file started
 * directly?" the entry point answers (issue #267). */
const onlyInNode = nodeOnly({ checker, sources: program.getSourceFiles().filter(isProjectFile), isProjectFile, relOf });

/** The source of `node`, with `true` or `false` for the questions answered
 * above: the converted program has no file to compare. */
function snippetOf(node) {
  const start = node.getStart(node.getSourceFile());
  let source = node.getText(node.getSourceFile());
  for (const { node: asked, answer } of onlyInNode.answers.toReversed()) {
    if (asked.getSourceFile() !== node.getSourceFile() || asked.getStart() < start || asked.end > node.end) continue;
    source = `${source.slice(0, asked.getStart() - start)}${answer}${source.slice(asked.end - start)}`;
  }
  return { span: spanOf(node), source };
}

function markUnsupported(node, construct) {
  const span = spanOf(node);
  const firstLine = node.getText(node.getSourceFile()).split("\n")[0];
  unsupported.push({
    file: relOf(node.getSourceFile()),
    line: span.line,
    column: span.column,
    construct,
    excerpt: shortened(firstLine),
  });
}

/** The source of an expression on one line, as much as a reason shows. */
const excerptOf = (node) => shortened(node.getText().replace(/\s+/g, " "));

const hasModifier = (node, kind) => (ts.canHaveModifiers(node) ? ts.getModifiers(node) ?? [] : []).some((m) => m.kind === kind);
const isExported = (node) => hasModifier(node, ts.SyntaxKind.ExportKeyword);
/** Whether `statement` only says that a name is there when the program runs
 * (`declare const VERSION: string`, issue #265). A `declare type` is a type
 * like any other, and a `const enum` has its values in the source. */
const isAmbient = (statement) => hasModifier(statement, ts.SyntaxKind.DeclareKeyword)
  && !ts.isTypeAliasDeclaration(statement) && !ts.isInterfaceDeclaration(statement) && !ts.isPropertyDeclaration(statement)
  && !(ts.isEnumDeclaration(statement) && hasModifier(statement, ts.SyntaxKind.ConstKeyword));
/** Whether `node` is a `declare global { .. }`. */
const isGlobalBlock = (node) => ts.isModuleDeclaration(node) && (node.flags & ts.NodeFlags.GlobalAugmentation) !== 0;
/** Whether `decl` is in such a statement, which has no value for it. */
const isDeclaredOnly = (decl) => ts.findAncestor(decl, isAmbient) !== undefined;
/** Whether the project's own code gives `decl` its value: any other name is
 * the runtime's, also where the project declares it (`declare const process`). */
const isOwn = (decl) => decl !== undefined && isProjectFile(decl.getSourceFile()) && !isDeclaredOnly(decl);
/** The names the project's `.d.ts` files declare for all its files. These
 * files are not part of the program. */
const declaredGlobals = new Set();
for (const file of declarationFiles) {
  const sf = ts.createSourceFile(file, readFileSync(file, "utf8"), options.target, true);
  const statements = ts.isExternalModule(sf) ? sf.statements.filter(isGlobalBlock).flatMap((s) => [...s.body.statements]) : sf.statements;
  for (const s of statements) {
    const names = ts.isVariableStatement(s) ? s.declarationList.declarations.map((d) => d.name)
      : ts.isTypeAliasDeclaration(s) || ts.isInterfaceDeclaration(s) ? [] : [s.name];
    for (const name of names) if (name && ts.isIdentifier(name)) declaredGlobals.add(name.text);
  }
}
/** A class member's name as the program sees it, `JSON.stringify`
 * included: `"content-type"` without its quotes and `0x10` as `16`
 * (issue #147), `#secret` without the `#`. */
function plainName(name) {
  if (ts.isPrivateIdentifier(name)) return name.text.slice(1);
  const written = ts.isComputedPropertyName(name) ? name.expression : name;
  const literal = ts.isStringLiteralLike(written) || ts.isNumericLiteral(written);
  return literal ? readable(written.text, name) : name.getText();
}

/** The member name `text`, or as the source of `node` writes it when half a
 * character is in it (`"\uD800"`): JSON with one is refused as a whole. */
const halfNames = new Set();
function readable(text, node) {
  if (text.isWellFormed()) return text;
  if (!halfNames.has(node)) markUnsupported(node, "member name with half a character");
  halfNames.add(node);
  return node.getText();
}

function typeOfSymbol(symbol, at) {
  if (typeof checker.getTypeOfSymbol === "function") return checker.getTypeOfSymbol(symbol);
  return checker.getTypeOfSymbolAtLocation(symbol, at);
}

// ---------------------------------------------------------------- types

/** Where a name is declared: the value when a type shares the name
 * (`const Color` next to `type Color`), which is one symbol to the checker
 * (issue #144). An import has no value of its own there. */
function declarationOf(symbol) {
  return symbol?.valueDeclaration ?? symbol?.declarations?.find(importDeclarationOf) ?? symbol?.declarations?.[0];
}

/** Where the interface `type` is declared, undefined for another type. By
 * the type, not its symbol: `Point` and `typeof Point` of an `interface
 * Point` next to a `function Point` have the same one. */
function interfaceOf(type) {
  const declared = type.objectFlags & ts.ObjectFlags.Reference ? type.target : type;
  if (!(declared.objectFlags & ts.ObjectFlags.Interface)) return undefined;
  return type.symbol?.declarations?.find(ts.isInterfaceDeclaration);
}

/** Whether `decl` is an item of its module, which a type can name. One
 * declared in a function, a block or a `namespace` is not (issue #148):
 * by its name it was a missing item, or another one of that name. */
const isItem = (decl) => isOwn(decl) && ts.isSourceFile(decl.parent);

function literalValue(type) {
  if (type.flags & ts.TypeFlags.BooleanLiteral) return checker.typeToString(type) === "true";
  return type.value;
}

/** The IR type of a checker type. `expandAlias`, the symbol of the alias
 * being declared, keeps its own definition from collapsing into a reference
 * to itself. */
function convert(type, depth = 0, expandAlias = undefined) {
  if (depth > MAX_TYPE_DEPTH) return onlyNamed(type);
  if (again > 0) writtenAgain += 1;
  const next = (t) => convert(t, depth + 1);
  const alias = type.aliasSymbol;
  if (alias && alias !== expandAlias) {
    // Not `declarationOf`: a value of the same name is no alias.
    const decl = alias.declarations?.find(ts.isTypeAliasDeclaration);
    if (isItem(decl)) {
      return {
        kind: "named",
        name: alias.name,
        file: relOf(decl.getSourceFile()),
        args: deeper(2, () => (type.aliasTypeArguments ?? []).map(next)),
      };
    }
    if (alias.name === "Record" && decl && isLibFile(decl.getSourceFile()) && type.aliasTypeArguments?.length === 2) {
      const [key, value] = type.aliasTypeArguments;
      return writtenOut(type, 1, () => ({ kind: "record", key: next(key), value: next(value) }));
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
    const value = literalValue(type);
    // Half a character (`"\uD800"`): JSON with one is refused as a whole.
    if (typeof value === "string" && !value.isWellFormed()) return { kind: "other", text: JSON.stringify(value) };
    return { kind: "literal", value };
  }
  if (f & ts.TypeFlags.String) return { kind: "string" };
  if (f & ts.TypeFlags.Number) return { kind: "number" };
  if (f & ts.TypeFlags.BigInt) return { kind: "bigint" };
  // `this` as a type (`add(n: number): this`): the class it is written in.
  if (f & ts.TypeFlags.TypeParameter && type.isThisType) return next(checker.getBaseConstraintOfType(type));
  if (f & ts.TypeFlags.TypeParameter) return { kind: "type_param", name: type.symbol?.name ?? checker.typeToString(type) };
  if (type.isUnion()) {
    const types = waitedFor(type.types);
    if (types.length === 1) return next(types[0]);
    return writtenOut(type, 2, () => {
      const members = unionMembers(types, next);
      return members.length === 1 ? members[0] : { kind: "union", types: members };
    });
  }
  if (type.isIntersection()) return writtenOut(type, 2, () => ({ kind: "intersection", types: type.types.map(next) }));
  if (f & ts.TypeFlags.Object) return convertObject(type, depth, next);
  return onlyNamed(type);
}

/** The members of a union once its promises are waited for: `void |
 * Promise<void>` is `void` (issue #269). */
function waitedFor(types) {
  if (!namesAsync || !types.some(isPromise)) return types;
  const values = types.map((t) => (isPromise(t) ? checker.getTypeArguments(t)[0] ?? t : t)).flatMap((t) => (t.isUnion() ? t.types : [t]));
  return values.filter((t, i) => values.indexOf(t) === i);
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
  if (checker.isArrayType(type)) {
    return writtenOut(type, 1, () => ({ kind: "array", element: next(checker.getTypeArguments(type)[0]) }));
  }
  if (checker.isTupleType(type)) {
    return writtenOut(type, 2, () => ({ kind: "tuple", elements: checker.getTypeArguments(type).map(next) }));
  }
  const symbol = type.symbol;
  const decl = interfaceOf(type) ?? declarationOf(symbol);
  const typeArgs = type.objectFlags & ts.ObjectFlags.Reference ? checker.getTypeArguments(type) : [];
  if (decl && isProjectFile(decl.getSourceFile()) && (ts.isClassDeclaration(decl) || ts.isInterfaceDeclaration(decl))) {
    if (isItem(decl)) {
      // `extends Shape` gives the parent's `this` as one more argument.
      const own = typeArgs.slice(0, type.target?.typeParameters?.length ?? 0);
      return { kind: "named", name: symbol.name, file: relOf(decl.getSourceFile()), args: deeper(2, () => own.map(next)) };
    }
    if (ts.isClassDeclaration(decl)) return onlyNamed(type);
  }
  // `process`, `fs`, `process.stdout.write` as a value: only what they give
  // has a type.
  if (decl && isNodeFile(decl.getSourceFile())) {
    return symbol.name === "Argv" ? { kind: "array", element: { kind: "string" } } : { kind: "any" };
  }
  if (decl && isLibFile(decl.getSourceFile())) {
    switch (symbol.name) {
      // What waits for it gets its value.
      case "Promise":
      case "PromiseLike":
        return next(typeArgs[0]);
      case "Map":
      case "ReadonlyMap":
        return writtenOut(type, 1, () => ({ kind: "map", key: next(typeArgs[0]), value: next(typeArgs[1]) }));
      case "Set":
      case "ReadonlySet":
        return writtenOut(type, 1, () => ({ kind: "set", element: next(typeArgs[0]) }));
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
        return writtenOut(type, 1, () => ({ kind: "generator", element: next(typeArgs[0]) }));
      default:
        break;
    }
  }
  return unnamed(type, decl, depth, next);
}

/** The object types whose fields are written out, for `orderFields`. */
const layouts = [];
function laidOut(type, fields) {
  layouts.push({ type, fields });
  return fields;
}

/** An object type by what is in it: a function, a dictionary (`{ [word:
 * string]: number }` is `Record<string, number>`, issue #149) or its
 * fields. One of two kinds at once has no Rust type to be, nor has a
 * function with type parameters of its own: `other`, saying which. */
function unnamed(type, decl, depth, next) {
  const calls = checker.getSignaturesOfType(type, ts.SignatureKind.Call);
  const constructs = checker.getSignaturesOfType(type, ts.SignatureKind.Construct);
  const props = checker.getPropertiesOfType(type);
  const keyed = checker.getIndexInfosOfType(type);
  const kinds = props.length + keyed.length + calls.length + constructs.length;
  // Other library classes and interfaces (Date, Promise, ...); library
  // mapped types (Pick, Omit, Partial) are plain objects below.
  const library = decl && isLibFile(decl.getSourceFile()) && (ts.isInterfaceDeclaration(decl) || ts.isClassDeclaration(decl));
  if (kinds === 1 && calls.length === 1 && !calls[0].typeParameters?.length) {
    return writtenOut(type, 3, () => convertSignature(calls[0], depth));
  }
  if (kinds === 1 && keyed.length === 1) {
    const [{ keyType, type: value, declaration }] = keyed;
    return writtenOut(type, 1, () => ({
      kind: "record", key: next(keyType), value: typeAt(declaration?.type, value, false, () => next(value)),
    }));
  }
  if (library) return onlyNamed(type);
  if (calls.length > 0 || constructs.length > 0) {
    return onlyNamed(type, kinds > 1 ? "a call or construct signature beside other members"
      : calls.length > 0 ? "a call signature with type parameters" : "a construct signature");
  }
  if (keyed.length > 0) return onlyNamed(type, `an index signature beside ${props.length > 0 ? "properties" : "another"}`);
  return writtenOut(type, 3, () => ({
    kind: "object", fields: laidOut(type, inDeclarationOrder(props).map((p) => fieldOf(p, decl, depth))),
  }), true);
}

/** `other` for a type that is not read: how the checker writes it, and `why`
 * when that is a name, which does not tell. A project's own `Date` (declared
 * in a function, or not read past a limit) must not look like the library's,
 * which the rules know by this text. */
function onlyNamed(type, why = undefined) {
  const text = checker.typeToString(type);
  if (why !== undefined && (type.aliasSymbol || interfaceOf(type))) return { kind: "other", text: `${text} (${why})` };
  const decl = type.aliasSymbol?.declarations?.[0] ?? declarationOf(type.symbol);
  return { kind: "other", text: text === "Date" && isProjectFile(decl?.getSourceFile()) ? "Date (of the project)" : text };
}

/** The types being written out, the outermost first, how many of them are
 * object types, and the levels of JSON they take. What `convert` reads from
 * a node starts its depth again, so the depth alone ends no type that holds
 * itself (issue #141). */
const writing = new Set();
let objects = 0;
let levels = 0;

/** What was written out before: the declaration of a type, so that every
 * `Pair<..>` is one, or a type without one. Each is read freely once, which
 * the size of the sources bounds; inside one read `again`, `writtenAgain`
 * counts the types (issue #168). */
const writtenBefore = new Set();
let again = 0;
let writtenAgain = 0;

/** What `read()` gives for `type`, a type its place holds as a whole, not
 * by a name, taking `cost` levels of JSON. Inside itself (`interface
 * Options { nested?: Partial<Options> }`, a local `type Step = (next: Step)
 * => Step`) and past the limits it is only named: a use of it is refused
 * with that name, and the rest is read. */
function writtenOut(type, cost, read, object = false) {
  if (writing.has(type) || (object && objects >= MAX_TYPE_DEPTH) || levels >= MAX_JSON_LEVELS
    || (again > 0 && writtenAgain >= MAX_WRITTEN_AGAIN)) {
    return onlyNamed(type);
  }
  const what = type.aliasSymbol?.declarations?.[0] ?? declarationOf(type.symbol) ?? type;
  const before = writtenBefore.has(what);
  writtenBefore.add(what);
  writing.add(type);
  if (object) objects += 1;
  if (before) again += 1;
  try {
    return deeper(cost, read);
  } finally {
    writing.delete(type);
    if (object) objects -= 1;
    if (before) again -= 1;
  }
}

/** `read()`, `cost` levels of JSON further in. */
function deeper(cost, read) {
  levels += cost;
  try {
    return read();
  } finally {
    levels -= cost;
  }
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
  const type = { kind: "function", params, returns: convert(checker.getReturnTypeOfSignature(signature), depth + 1) };
  callbacks.register(type, signature);
  return type;
}

/** The IR type of a written type annotation. Unions are split by the
 * annotation, so `Transaction | null` keeps the alias name instead of the
 * checker's flattened member list. */
function convertNode(node, expandAlias = undefined) {
  if (ts.isParenthesizedTypeNode(node)) return convertNode(node.type, expandAlias);
  if (ts.isUnionTypeNode(node)) return deeper(2, () => convertUnionNode(node));
  if (ts.isIntersectionTypeNode(node)) {
    return deeper(2, () => ({ kind: "intersection", types: node.types.map((t) => convertNode(t)) }));
  }
  // `type ByKind = Record<Kind, number>`: the checker gives the type the
  // name `ByKind`, and only the node still says `Record`.
  if (expandAlias !== undefined && ts.isTypeReferenceNode(node) && node.typeArguments?.length === 2) {
    const decl = checker.getSymbolAtLocation(node.typeName)?.declarations?.[0];
    if (decl && isLibFile(decl.getSourceFile()) && node.typeName.getText() === "Record") {
      const [key, value] = deeper(1, () => node.typeArguments.map((t) => convertNode(t)));
      return { kind: "record", key, value };
    }
  }
  return convert(checker.getTypeFromTypeNode(node), 0, expandAlias);
}

function convertUnionNode(node) {
  if (namesAsync && node.types.some((t) => isPromise(checker.getTypeFromTypeNode(t)))) return convert(checker.getTypeFromTypeNode(node));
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

/** The annotation's type when there is one, the checker's otherwise. */
function annotated(typeNode, fallback) {
  return typeNode ? convertNode(typeNode) : convert(fallback());
}

/** The type of a member whose annotation is `node`: by the annotation while
 * it still says what the checker gives. The `v: T` of a `Box<number>` or of
 * an interface that extends it, and a member of a mapped type, may be
 * another type, which `read()` reads. */
function typeAt(node, type, optional, read) {
  if (node === undefined) return read();
  const written = checker.getTypeFromTypeNode(node);
  return written === type || sameMembers(written, type, optional) ? convertNode(node) : read();
}

/** Whether two types have the same members, `undefined` aside for an
 * optional property: `?` adds it, and it is all that is left of a `host?:
 * never`. Each two types are compared once, not once for every field. */
const compared = { required: new Map(), optional: new Map() };
function sameMembers(written, type, optional) {
  const known = compared[optional ? "optional" : "required"];
  if (!known.has(written)) known.set(written, new Map());
  const answers = known.get(written);
  if (!answers.has(type)) {
    const aside = optional ? ts.TypeFlags.Undefined | ts.TypeFlags.Never : 0;
    const parts = (t) => (t.isUnion() ? t.types : [t]).filter((m) => !(m.flags & aside));
    const [says, given] = [new Set(parts(written)), parts(type)];
    answers.set(type, given.length === says.size && given.every((t) => says.has(t)));
  }
  return answers.get(type);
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
  const type = typeOfSymbol(symbol, decl ?? at);
  let ty = typeAt(typeNode, type, optional, () => convert(type, depth + 1));
  if (optional) ty = withoutUndefined(ty);
  const readonly = decl !== undefined && hasModifier(decl, ts.SyntaxKind.ReadonlyKeyword);
  return { name: decl?.name ? readable(symbol.name, decl.name) : symbol.name, ty, optional, readonly };
}

// ------------------------------------------------------------ functions

/** Every function-like unit (functions, arrow constants, methods,
 * constructors) by its declaration node, for the throw and mutation passes. */
const units = new Map();
/** IR constants by their declaration node (a variable, a name in a
 * top-level destructuring or a static field), for the mutation pass. */
const constItems = new Map();
/** Whether a method gives back its own object (`returnsThis`), once known. */
const givesThis = new Map();
/** IR classes by their declaration node. */
const classItems = new Map();
/** The project classes another one extends. */
const extendedClasses = new Set();
/** The getters for `name` and `message` in error classes. */
const errorGetters = [];
/** The error classes with type parameters (issue #226). */
const genericErrors = [];
/** The code that gives constants their first values (an initializer, with
 * the defaults of a pattern), and the constants it is for. */
const constValues = [];
/** Each module's top-level code (its statements and the first values of
 * its variables), for the mutation pass. */
const topLevelBodies = [];

const ASSIGNMENTS = new Set([
  ts.SyntaxKind.EqualsToken, ts.SyntaxKind.PlusEqualsToken, ts.SyntaxKind.MinusEqualsToken,
  ts.SyntaxKind.AsteriskEqualsToken, ts.SyntaxKind.SlashEqualsToken, ts.SyntaxKind.PercentEqualsToken,
  ts.SyntaxKind.AsteriskAsteriskEqualsToken, ts.SyntaxKind.AmpersandEqualsToken, ts.SyntaxKind.BarEqualsToken,
  ts.SyntaxKind.CaretEqualsToken, ts.SyntaxKind.LessThanLessThanEqualsToken,
  ts.SyntaxKind.GreaterThanGreaterThanEqualsToken, ts.SyntaxKind.GreaterThanGreaterThanGreaterThanEqualsToken,
  ts.SyntaxKind.BarBarEqualsToken, ts.SyntaxKind.AmpersandAmpersandEqualsToken,
  ts.SyntaxKind.QuestionQuestionEqualsToken,
]);

/** The declaration of an overloaded function, method or constructor that has
 * the body, given any of them (issue #281): for a call and for a name the
 * checker gives a signature, which is no unit. */
function withBody(decl) {
  if (decl === undefined || !ts.isFunctionLike(decl) || decl.body !== undefined) return decl;
  return decl.symbol?.declarations?.find((d) => d.kind === decl.kind && d.body !== undefined) ?? decl;
}

function resolvedDeclaration(call) {
  // `new` of a project class and `super(...)` go to what that class's own
  // construction runs first. The checker's signature of a class with no
  // constructor is its nearest ancestor's constructor, which skips the
  // field initializers of the classes in between (issue #37: `Later
  // extends Dated extends Root`, where only `Root` has a constructor and
  // `Dated` has `on = new Date()`).
  if (ts.isNewExpression(call)) {
    // Through an import (`import { Holder } from "./meeting"`) to the class.
    const cls = declarationOf(targetSymbol(checker.getSymbolAtLocation(call.expression)));
    const unit = cls && ts.isClassDeclaration(cls) ? constructionUnit(cls) : undefined;
    if (unit) return unit;
  }
  if (ts.isCallExpression(call) && call.expression.kind === ts.SyntaxKind.SuperKeyword) {
    const cls = ts.findAncestor(call, ts.isClassDeclaration);
    const parent = cls && parentClass(cls);
    const unit = parent ? constructionUnit(parent) : undefined;
    if (unit) return unit;
  }
  const decl = withBody(checker.getResolvedSignature(call)?.declaration);
  if (decl && units.has(decl)) return decl;
  // `const bump: Run = (store) => ..`: the signature is the one of `Run`.
  const callee = bare(call.expression);
  const named = ts.isCallExpression(call) && (ts.isIdentifier(callee) || ts.isPropertyAccessExpression(callee))
    ? targetSymbol(checker.getSymbolAtLocation(callee))?.valueDeclaration : undefined;
  const isConst = named !== undefined && ts.isVariableDeclaration(named) && (ts.getCombinedNodeFlags(named) & ts.NodeFlags.Const) !== 0;
  return isConst && units.has(named.initializer) ? named.initializer : undefined;
}

/** The class a class declaration extends, when it is a project class. */
function parentClass(cls) {
  const clause = cls.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword);
  const expr = clause?.types[0]?.expression;
  const decl = expr && declarationOf(targetSymbol(checker.getSymbolAtLocation(expr)));
  return decl && ts.isClassDeclaration(decl) ? decl : undefined;
}

/** The unit `new` of a class runs: its constructor; with none, its field
 * initializers (a unit of the class itself, whose implicit `super()` is
 * added below); with neither, what its parent's `new` runs (issue #35:
 * `class Job extends Entity` where only `Entity` has `at = new Date()`). */
function constructionUnit(cls, depth = 0) {
  const ctor = cls.members.find((m) => ts.isConstructorDeclaration(m) && m.body);
  if (ctor && units.has(ctor)) return ctor;
  if (units.has(cls)) return cls;
  const parent = parentClass(cls);
  return parent && depth < 32 ? constructionUnit(parent, depth + 1) : undefined;
}

const isJsonParse = jsonParser(ts, checker, isProjectFile);
/** The function of `Object` or `Reflect` a call calls, by whatever name. */
const libraryCall = libraryCalls(checker, isProjectFile);

/** `JSON.parse(...)`, or a `...Sync` function of a runtime module that
 * throws on failure (`readFileSync` imported from `node:fs`, or called as
 * `fs.readFileSync` on its default or namespace import). */
function isThrowingRuntimeCall(call) {
  if (isJsonParse(bare(call.expression))) return true;
  const name = fsFunctionName(call);
  return name !== undefined && name.endsWith("Sync");
}

/** `node:fs` functions that change files in a way no runtime function does
 * in v1 (the runtime has `writeFileSync`, `appendFileSync` and
 * `mkdirSync`): marked unsupported with `FILE_OPERATION_OUTSIDE_V1`, and
 * convert stops before any model call. */
const FILE_CHANGES_OUTSIDE_V1 = new Set([
  "unlinkSync", "unlink", "rmSync", "rm", "rmdirSync", "rmdir", "renameSync", "rename", "copyFileSync", "copyFile",
  "cpSync", "cp", "truncateSync", "truncate", "symlinkSync", "symlink", "linkSync", "link", "chmodSync", "chmod",
  "utimesSync", "utimes", "mkdtempSync", "mkdtemp", "createWriteStream", "writeSync", "writeFile", "appendFile",
  "mkdir",
  // Raw descriptors (issue #21): the runtime has no open file handles.
  "openSync", "open",
]);
const FILE_OPERATION_OUTSIDE_V1 = "file operation outside the v1 range";

/** What only Node can do ([`nodeOnly`]): `NODE_OUTSIDE_V1 (<what>)`, read
 * like local time. */
const NODE_OUTSIDE_V1 = "Node feature outside the v1 range";

/** Marks `call` when it changes files in a way v1 cannot (once per call).
 * `fs.writeSync(1 | 2 | process.stdout.fd | process.stderr.fd, s)` is
 * output (`js::stdout_write`/`js::stderr_write`), not a file change.
 * `process.umask(mask)` changes the mode of every file made later in the
 * process: the runtime takes a `mode` per call instead. `process.umask()`
 * with no argument only reads it, and is not marked. */
function markFileOperation(call) {
  let name = fsFunctionName(call);
  if (name === "writeSync" && writesStandardStream(call.arguments[0])) return;
  if (name === undefined && callsUmask(call) && call.arguments.length > 0) name = "process.umask";
  else if (name === undefined || !FILE_CHANGES_OUTSIDE_V1.has(name)) return;
  markFileOperationOnce(call, name);
}

/** A file-making call whose permission bits the frontend cannot follow
 * (issue #45): convert stops before any model call, since no answer
 * could be checked. */
const FILE_MODE_UNKNOWN = "file mode source unknown";

function markFileOperationOnce(node, name) {
  markOnce(node, `${FILE_OPERATION_OUTSIDE_V1} (${name})`);
}

function markOnce(node, construct) {
  const span = spanOf(node);
  const file = relOf(node.getSourceFile());
  if (unsupported.some((u) => u.file === file && u.line === span.line && u.column === span.column && u.construct === construct)) return;
  markUnsupported(node, construct);
}

/** Marks Node's `umask` taken as a value instead of called (`const u =
 * process.umask; u(0o077)`, issue #35): what it is called with later is
 * not known, so it is outside v1 like a call that sets a mask. The name in
 * its own import or destructuring is not a use; a call through such a
 * name is checked as a call. */
function markUmaskValue(node) {
  if (!ts.isPropertyAccessExpression(node) && !ts.isElementAccessExpression(node) && !ts.isIdentifier(node)) return;
  if (ts.isIdentifier(node)) {
    const p = node.parent;
    if (ts.isImportSpecifier(p) || ts.isBindingElement(p) || ts.isImportClause(p) || ts.isNamespaceImport(p)) return;
    if ((ts.isPropertyAccessExpression(p) || ts.isPropertyAssignment(p)) && p.name === node) return;
  }
  if (!isUmaskReference(node)) return;
  let outer = node;
  while (ts.isParenthesizedExpression(outer.parent) || ts.isNonNullExpression(outer.parent)) outer = outer.parent;
  if (ts.isCallExpression(outer.parent) && outer.parent.expression === outer) return;
  markFileOperationOnce(node, "process.umask");
}

const changesFiles = (name) => MODE_CALLS.has(name) || FILE_CHANGES_OUTSIDE_V1.has(name);

/** Marks a `node:fs` function that changes files where it is not
 * called by a name the frontend follows (issue #45): `fs["mkdirSync"](..)`,
 * `(0, fs.mkdirSync)(..)`, passed or stored as a value (outside a `const`
 * alias), or the declared type of a value (`mk: typeof fs.mkdirSync`). The
 * `fs` module itself as a value (`const f = fs`, `io = fs`, `use(fs)`)
 * too: what is called through it cannot be followed (issue #47). Its calls
 * cannot be recorded, so the conversion stops before any model call. Type
 * computations (`Parameters<typeof writeFileSync>[2]`) make no value and
 * are left alone (issue #47). Walks every node of a project file
 * ([`moduleOf`]). */
function markFsWriteValue(node) {
  if (ts.isTypeQueryNode(node)) {
    if (!declaresValue(node)) return;
    const n = node.exprName;
    const name = ts.isQualifiedName(n) ? (fsModule(n.left) ? n.right.text : undefined) : fsFunctionOf(n);
    if (name !== undefined && MODE_CALLS.has(name)) markFileOperationOnce(node, `typeof ${name}`);
    return;
  }
  if (ts.isElementAccessExpression(node) && fsModule(node.expression)) {
    const key = node.argumentExpression;
    if (!ts.isStringLiteralLike(key)) markFileOperationOnce(node, "fs[...]");
    else if (changesFiles(key.text)) markFileOperationOnce(node, `fs["${key.text}"]`);
    return;
  }
  if (!ts.isPropertyAccessExpression(node) && !ts.isIdentifier(node)) return;
  if (ts.isIdentifier(node)) {
    const p = node.parent;
    // `{ mkdirSync }`, `{ fs }`: the imported function or module as a
    // property value.
    if (ts.isShorthandPropertyAssignment(p)) {
      const decl = declarationOf(checker.getShorthandAssignmentValueSymbol(p));
      if (decl === undefined || !fsImport(decl)) return;
      if (ts.isImportSpecifier(decl)) {
        const name = (decl.propertyName ?? decl.name).text;
        if (changesFiles(name)) markFileOperationOnce(node, `${name} as a value`);
      } else {
        markFileOperationOnce(node, "fs as a value");
      }
      return;
    }
    // An `export { writeFileSync as save }` is followed where `save` is
    // imported and called ([`reexportedFsName`]).
    if (ts.isImportSpecifier(p) || ts.isExportSpecifier(p) || ts.isBindingElement(p) || ts.isImportClause(p)
      || ts.isNamespaceImport(p) || ts.isTypeQueryNode(p) || ts.isQualifiedName(p) || p.name === node) return;
    // The module object (a namespace or default import), not a function
    // imported by name (`[readFileSync]` is no write).
    const decl = declarationOf(checker.getSymbolAtLocation(node));
    if (decl !== undefined && (ts.isNamespaceImport(decl) || ts.isImportClause(decl) || ts.isImportEqualsDeclaration(decl)) && fsImport(decl)) {
      if (moduleAsValue(node)) markFileOperationOnce(node, "fs as a value");
      return;
    }
  }
  const name = fsFunctionOf(node);
  if (name === undefined || !changesFiles(name)) return;
  let outer = node;
  while (ts.isParenthesizedExpression(outer.parent) || ts.isNonNullExpression(outer.parent)) outer = outer.parent;
  const p = outer.parent;
  if (ts.isCallExpression(p) && p.expression === outer) return;
  if (ts.isVariableDeclaration(p) && p.initializer === outer && ts.isIdentifier(p.name)
    && ts.isVariableDeclarationList(p.parent) && (p.parent.flags & ts.NodeFlags.Const) !== 0) return;
  markFileOperationOnce(node, `${name} as a value`);
}

/** Whether `node` takes `fs/promises`, or a function of it, to where its calls
 * are not known as such ([`callsPromisedFs`]): nothing there would tell of a
 * file that changes, or of a call that nothing waits for (PR #307). The module
 * may only be called through (`fsp.readFile(..)`), and `require(..)` of it may
 * be set to a `const` of this file. A function may get another name where its
 * type tells of the promise. */
function losesPromises(node) {
  // Nothing is called through `fsp.constants`.
  const isUntyped = (e) => (isAccess(e) ? keyOf(e) : e.text) !== "constants" && (checker.getTypeAtLocation(e).flags & ts.TypeFlags.Any) !== 0;
  if (ts.isExportDeclaration(node)) {
    // `export * from "fs"`, `export * as fsp from "fs/promises"`
    return !node.isTypeOnly && THROWING_MODULES.has(node.moduleSpecifier?.text) && !(node.exportClause && ts.isNamedExports(node.exportClause));
  }
  if (ts.isBindingElement(node)) {
    const from = ts.walkUpBindingElementsAndPatterns(node).initializer;
    if (from === undefined) return false;
    // `const { stat } = fs.promises`, `const { promises } = fs`
    if (isPromisesModule(from)) return node.dotDotDotToken !== undefined || !ts.isIdentifier(node.name) || isUntyped(node.name);
    return (node.propertyName ?? node.name).text === "promises" && fsModule(from);
  }
  if (ts.isExportSpecifier(node) || ts.isShorthandPropertyAssignment(node)) {
    if (node.isTypeOnly || node.parent.parent.isTypeOnly) return false;
    const from = node.parent.parent.moduleSpecifier?.text;
    const name = (node.propertyName ?? node.name).text;
    if (from !== undefined) return PROMISING_MODULES.has(from) ? name === "default" || isUntyped(node.name) : THROWING_MODULES.has(from) && name === "promises";
    const id = declarationOf(ts.isExportSpecifier(node) ? checker.getExportSpecifierLocalTargetSymbol(node) : checker.getShorthandAssignmentValueSymbol(node))?.name;
    return id !== undefined && (isPromisesModule(id) || (isPromisesFunction(id) && isUntyped(id)));
  }
  if (!ts.isIdentifier(node) && !isAccess(node) && !ts.isCallExpression(node)) return false;
  const p = node.parent;
  if (p.name === node || p.propertyName === node || ts.isTypeQueryNode(p) || ts.isQualifiedName(p) || ts.isPartOfTypeNode(node)) return false;
  const outer = wrapped(node);
  const { parent } = outer;
  if (isPromisesModule(node)) {
    if (isAccess(parent) && parent.expression === outer) return false;
    if (!ts.isVariableDeclaration(parent) || parent.initializer !== outer) return true;
    return !ts.isObjectBindingPattern(parent.name) && !(ts.isCallExpression(node) && (parent.parent.flags & ts.NodeFlags.Const) !== 0
      && (ts.getCombinedModifierFlags(parent) & ts.ModifierFlags.Export) === 0);
  }
  if (isPromisesFunction(node)) return isUntyped(node) && (ts.isElementAccessExpression(node) || !ts.isCallExpression(parent) || parent.expression !== outer);
  // `fs["promises"]`, or `fs.promises` of an `fs` from another file
  return isAccess(node) && keyOf(node) === "promises"
    && (fsModule(node.expression) || PROMISING_MODULES.has(checker.getTypeAtLocation(node).symbol?.name.slice(1, -1)));
}

/** Whether `e` is the module `fs/promises` in a form that is followed. */
function isPromisesModule(e) {
  e = bare(e);
  if (!fsModule(e) || !givesPromises(e)) return false;
  const decl = ts.isIdentifier(e) ? declarationOf(checker.getSymbolAtLocation(e)) : undefined;
  return decl === undefined || !ts.isImportSpecifier(decl) || ["promises", "default"].includes((decl.propertyName ?? decl.name).text);
}

/** Whether `e` is a function of `fs/promises`: `fsp.stat`, or one imported by
 * name. */
function isPromisesFunction(e) {
  e = bare(e);
  if (isAccess(e)) return isPromisesModule(e.expression);
  return ts.isIdentifier(e) && fsModule(e) && givesPromises(e) && !isPromisesModule(e);
}

/** Whether the `fs` module name `id` is used as a value: anything but
 * `fs.x`, `fs["x"]`, a call of it, or the object a `const { .. } = fs`
 * takes functions from (followed by [`fsFunctionOf`]). */
function moduleAsValue(id) {
  if (ts.isPartOfTypeNode(id)) return false;
  let outer = id;
  while (ts.isParenthesizedExpression(outer.parent) || ts.isNonNullExpression(outer.parent)) outer = outer.parent;
  const p = outer.parent;
  if ((ts.isPropertyAccessExpression(p) || ts.isElementAccessExpression(p)) && p.expression === outer) return false;
  if (ts.isCallExpression(p) && p.expression === outer) return false;
  return !(ts.isVariableDeclaration(p) && p.initializer === outer && ts.isObjectBindingPattern(p.name));
}

/** Whether the type query `node` (`typeof fs.mkdirSync`) is the declared
 * type of a value (a parameter, variable or property, also in a union with
 * `undefined` or `null`), not part of a type computation. */
function declaresValue(node) {
  let at = node;
  while (ts.isParenthesizedTypeNode(at.parent) || ts.isUnionTypeNode(at.parent)) at = at.parent;
  const p = at.parent;
  return (ts.isParameter(p) || ts.isVariableDeclaration(p) || ts.isPropertyDeclaration(p) || ts.isPropertySignature(p))
    && p.type === at;
}

/** Whether `e` is `process.<member>` on Node's global `process` (not a
 * project name `process`). */
function isGlobalProcess(e, member) {
  if (e === undefined || !ts.isPropertyAccessExpression(e) || e.name.text !== member) return false;
  const base = e.expression;
  if (!ts.isIdentifier(base) || base.text !== "process") return false;
  const decl = declarationOf(checker.getSymbolAtLocation(base));
  return !isOwn(decl);
}

const PROCESS_MODULES = new Set(["node:process", "process"]);

/** The import declaration `decl` (an import specifier, clause or
 * namespace import) belongs to, or undefined. */
function importDeclarationOf(decl) {
  let d = decl;
  while (d !== undefined && !ts.isImportDeclaration(d)) d = d.parent;
  return d;
}

/** Whether `key` (a property name or an element access argument) is the
 * string `name`: `.umask`, `["umask"]`. */
function isKey(key, name) {
  return key !== undefined && (ts.isIdentifier(key) || ts.isStringLiteral(key) || ts.isNoSubstitutionTemplateLiteral(key))
    && key.text === name;
}

/** Whether `e` is the global `name` (`globalThis`), not a project name. */
function isGlobalName(e, name) {
  if (!ts.isIdentifier(e) || e.text !== name) return false;
  const decl = declarationOf(checker.getSymbolAtLocation(e));
  return !isOwn(decl);
}

/** Whether `e` is Node's `process` object: the global (not a project name
 * `process`), `globalThis.process`, a default or namespace import of
 * `node:process`, or a local name set to one of these (`const p =
 * process`, issue #31). */
function isProcessObject(e, depth = 0) {
  while (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isNonNullExpression(e)) e = e.expression;
  if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
    const key = ts.isPropertyAccessExpression(e) ? e.name : e.argumentExpression;
    return isKey(key, "process") && isGlobalName(e.expression, "globalThis");
  }
  if (!ts.isIdentifier(e)) return false;
  const decl = declarationOf(checker.getSymbolAtLocation(e));
  if (decl === undefined) return e.text === "process";
  const from = importDeclarationOf(decl);
  if (from !== undefined) {
    return PROCESS_MODULES.has(from.moduleSpecifier.text) && (ts.isImportClause(decl) || ts.isNamespaceImport(decl));
  }
  if (ts.isVariableDeclaration(decl) && ts.isIdentifier(decl.name) && decl.initializer !== undefined && depth < 8) {
    return isProcessObject(decl.initializer, depth + 1);
  }
  return e.text === "process" && !isOwn(decl);
}

/** Whether `call` calls Node's `umask` (issue #29): on `process` (global,
 * `globalThis.process`, `import process from "node:process"`, `import * as
 * p from "node:process"`, `const p = process`), as a member or an element
 * (`process["umask"]`), imported by name (`import { umask } from
 * "node:process"`), or taken out of it (`const { umask } = process`). */
function callsUmask(call) {
  return isUmaskReference(call.expression);
}

/** Whether `callee` names Node's `umask` function, in any of the forms of
 * `callsUmask`. */
function isUmaskReference(callee) {
  while (ts.isParenthesizedExpression(callee) || ts.isNonNullExpression(callee)) callee = callee.expression;
  if (ts.isPropertyAccessExpression(callee)) return callee.name.text === "umask" && isProcessObject(callee.expression);
  if (ts.isElementAccessExpression(callee)) {
    return isKey(callee.argumentExpression, "umask") && isProcessObject(callee.expression);
  }
  if (!ts.isIdentifier(callee)) return false;
  const decl = declarationOf(checker.getSymbolAtLocation(callee));
  if (decl === undefined) return false;
  if (ts.isImportSpecifier(decl)) {
    const from = importDeclarationOf(decl);
    return from !== undefined && PROCESS_MODULES.has(from.moduleSpecifier.text)
      && (decl.propertyName ?? decl.name).text === "umask";
  }
  if (ts.isBindingElement(decl) && ts.isObjectBindingPattern(decl.parent)) {
    const key = decl.propertyName ?? decl.name;
    const holder = decl.parent.parent;
    return ts.isIdentifier(key) && key.text === "umask" && ts.isVariableDeclaration(holder)
      && holder.initializer !== undefined && isProcessObject(holder.initializer);
  }
  return false;
}

/** Whether a `writeSync` descriptor is standard output or error: the
 * literal 1 or 2, or `process.stdout.fd`/`process.stderr.fd`. */
function writesStandardStream(fd) {
  if (fd === undefined) return false;
  while (ts.isParenthesizedExpression(fd)) fd = fd.expression;
  if (ts.isNumericLiteral(fd)) return fd.text === "1" || fd.text === "2";
  return ts.isPropertyAccessExpression(fd) && fd.name.text === "fd"
    && (isGlobalProcess(fd.expression, "stdout") || isGlobalProcess(fd.expression, "stderr"));
}

/** Local time and the current time, which the runtime's `Date` (UTC only)
 * does not do: `LOCAL_TIME_OUTSIDE_V1 (<what>)`. */
const LOCAL_TIME_OUTSIDE_V1 = "local time outside the v1 range";
/** The local time that only makes a `Date` (`new Date(2024, 0, 31)`). */
const LOCAL_DATE = "new Date(year, month, ...)";
const LOCAL_DATE_METHODS = new Set([
  "getFullYear", "getYear", "getMonth", "getDate", "getDay", "getHours", "getMinutes", "getSeconds",
  "getMilliseconds", "getTimezoneOffset", "setFullYear", "setYear", "setMonth", "setDate", "setHours",
  "setMinutes", "setSeconds", "setMilliseconds", "toString", "toDateString", "toTimeString", "toLocaleString",
  "toLocaleDateString", "toLocaleTimeString",
]);

/** Whether `e` names the global `Date` (not a project name `Date`). */
function isGlobalDate(e) {
  if (!ts.isIdentifier(e) || e.text !== "Date") return false;
  const decl = declarationOf(checker.getSymbolAtLocation(e));
  return !isOwn(decl);
}

/** Whether `e` is a `Date` object (the library's `Date` type), also when
 * its type allows `undefined` or `null` (`d?.getHours()` on a
 * `Date | undefined`, issue #31). */
function isDate(e) {
  const symbol = checker.getNonNullableType(checker.getTypeAtLocation(e)).getSymbol();
  const decl = symbol?.declarations?.[0];
  return symbol?.name === "Date" && decl !== undefined && isLibFile(decl.getSourceFile());
}

/** Date text JavaScript reads as UTC: a date alone (`2024-01-31`,
 * `2024-01`, `+010000`) or a date and time with `Z` or an offset. A date
 * and time without one (`2024-01-31T09:00`), and any other form, is local
 * time. */
const UTC_DATE_TEXT = /^(\d{4}|[+-]\d{6})(-\d{2}(-\d{2})?)?(T\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:\d{2}))?$/;
/** The end of a date text built with a time and no zone (`${day}T09:00`). */
const LOCAL_TIME_END = /^[-/\d]*[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?$/;

/** Whether `new Date(arg)` or `Date.parse(arg)` needs the local time zone
 * on every run: text written in the code (a literal, a constant of literal
 * type) that is a date (`"none"` is an invalid one everywhere) and not UTC
 * text, or a template or a `+` that ends in a time without a zone
 * (`${day}T00:00:00`, `day + " 09:30"`). Other text from data (issue #31) is for the runtime: `js::date_parse`
 * reads it as Node does and stops the program at text that needs the local
 * time zone (issue #183). */
function readsLocalText(arg) {
  const local = (text) => !UTC_DATE_TEXT.test(text) && !Number.isNaN(Date.parse(text));
  let e = arg;
  while (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isNonNullExpression(e)) e = e.expression;
  if (ts.isStringLiteral(e) || ts.isNoSubstitutionTemplateLiteral(e)) return local(e.text);
  const end = ts.isTemplateExpression(e) ? e.templateSpans.at(-1).literal
    : ts.isBinaryExpression(e) && e.operatorToken.kind === ts.SyntaxKind.PlusToken ? e.right : undefined;
  if (end !== undefined && LOCAL_TIME_END.test(end.text ?? "")) return true;
  const type = checker.getTypeAtLocation(e);
  const parts = type.isUnion() ? type.types : [type];
  return parts.some((t) => {
    // A type parameter by its constraint (`T extends "2024-01-01T09:00"`).
    const base = checker.getBaseConstraintOfType(t) ?? t;
    return (base.isUnionOrIntersection() ? base.types : [base]).some((p) => p.isStringLiteral() && local(p.value));
  });
}

/** `now` or `parse` where `e` is that function of `Date`, also by another
 * name (`const { now } = Date`). */
function dateFunction(e) {
  const callee = bare(e);
  if (isAccess(callee) && isGlobalDate(bare(callee.expression))) return keyOf(callee);
  const [signature, other] = checker.getTypeAtLocation(callee).getCallSignatures();
  const made = other === undefined ? signature?.declaration : undefined;
  return made && isLibFile(made.getSourceFile()) && made.parent?.name?.text === "DateConstructor" ? made.name?.text : undefined;
}

/** What local-time or current-time `Date` use a node is
 * (`Date.getFullYear`, `new Date()`, `Date.now`), or undefined.
 * `new Date(ms)` is UTC; `new Date(text)` and `Date.parse(text)` are
 * local time when the code itself writes such text (`readsLocalText`). */
function localTimeUse(node) {
  if (ts.isNewExpression(node) && isGlobalDate(node.expression)) {
    const n = node.arguments?.length ?? 0;
    if (n === 0) return "new Date()";
    if (n >= 2) return LOCAL_DATE;
    return readsLocalText(node.arguments[0]) ? "new Date(text)" : undefined;
  }
  // `function stamp(clock = Date.now)`: what it is given to calls it.
  if (isAccess(node)) {
    const outer = wrapped(node);
    const isCalled = ts.isCallExpression(outer.parent) && outer.parent.expression === outer;
    return keyOf(node) === "now" && !isCalled && isGlobalDate(bare(node.expression)) ? "Date.now" : undefined;
  }
  if (!ts.isCallExpression(node)) return undefined;
  if (isGlobalDate(node.expression)) return "Date()";
  const callee = node.expression;
  const read = dateFunction(callee);
  if (read === "now") return "Date.now";
  if (read === "parse") return node.arguments.length > 0 && readsLocalText(node.arguments[0]) ? "Date.parse(text)" : undefined;
  if (!ts.isPropertyAccessExpression(callee)) return undefined;
  const name = callee.name.text;
  if (LOCAL_DATE_METHODS.has(name) && isDate(callee.expression)) return `Date.${name}`;
  return undefined;
}

/** Code that may go on after what follows it (issue #269), read like local
 * time: a stop where the entry point reaches it, a note elsewhere.
 * `ASYNC_OUTSIDE_V1 (<form>)`. */
const ASYNC_OUTSIDE_V1 = "asynchronous code outside the v1 range";
const PROMISE_METHODS = new Set(["then", "catch", "finally"]);
/** What Node tells the program of when nothing catches a rejection. */
const REJECTION_EVENTS = new Set(["unhandledRejection", "uncaughtException", "uncaughtExceptionMonitor"]);
/** Where a promise is waited for (`settled`), by `file:line`. */
const waits = new Map();
/** Whether the program ends with a call whose error nothing catches. */
let unhandled = false;
/** Without one of these words nothing is asked of the checker. */
const namesAsync = files.some((rel) => /\b(async|await|Promise(Like)?|promises|then)\b|\bimport\s*\(/.test(program.getSourceFile(path.join(root, rel))?.text ?? ""));
const namesPromises = files.some((rel) => /\bpromises\b/.test(program.getSourceFile(path.join(root, rel))?.text ?? ""));

/** Whether `type` is a `Promise`, or may be one. */
function isPromise(type) {
  if (type.isUnionOrIntersection()) return type.types.some(isPromise);
  const { symbol } = type;
  return (symbol?.name === "Promise" || symbol?.name === "PromiseLike") && isLibFile(declarationOf(symbol)?.getSourceFile());
}

/** Whether `e` has a stack to report, or nothing tells what it is. */
function isError(e) {
  const type = checker.getTypeAtLocation(e);
  return (type.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown)) !== 0 || checker.getPropertyOfType(type, "stack") !== undefined;
}

/** The type of what `fn` gives what waits for it. */
function returnedType(fn) {
  const type = checker.getReturnTypeOfSignature(checker.getSignatureFromDeclaration(fn));
  return isPromise(type) ? promisedValue(type) : type;
}

/** Whether calling `e`, a function, gives a promise. */
function givesPromise(e) {
  return checker.getTypeAtLocation(e).getCallSignatures().some((signature) => isPromise(checker.getReturnTypeOfSignature(signature)));
}

/** The form in which `node` may do things in another order than the text, if
 * it does. `async` functions whose promise is waited for where it is made do
 * not: they are plain functions (`settled`). What is not waited for there is
 * found by its type, so a value whose type tells of a promise may only go
 * where the type of the place tells of it too (`losesPromise`). */
function asyncUse(node) {
  return namesAsync ? asyncForm(node) ?? misplaced(node) : undefined;
}

function asyncForm(node) {
  if (ts.isFunctionLike(node)) {
    if (!hasModifier(node, ts.SyntaxKind.AsyncKeyword)) return undefined;
    return node.asteriskToken ? "async generator" : settled(node);
  }
  if (ts.isVariableDeclarationList(node) && (node.flags & ts.NodeFlags.AwaitUsing) === ts.NodeFlags.AwaitUsing) return "await using";
  if (ts.isBindingElement(node)) return isPromise(checker.getTypeAtLocation(node.name)) ? "a promise kept for later" : undefined;
  if (ts.isTaggedTemplateExpression(node)) {
    const given = ts.isTemplateExpression(node.template) ? node.template.templateSpans.map((span) => span.expression) : [];
    return [node, ...given].some((e) => mentionsPromise(checker.getTypeAtLocation(e))) ? "a tagged template with a promise" : undefined;
  }
  // `store.rows`, a getter that gives a promise.
  if (ts.isPropertyAccessExpression(node) && checker.getSymbolAtLocation(node.name)?.flags & ts.SymbolFlags.Accessor) {
    return isPromise(checker.getTypeAtLocation(node)) ? unawaited(node) : undefined;
  }
  if (ts.isForOfStatement(node)) {
    if (!node.awaitModifier) return undefined;
    return readsLines(node.expression) ? "for await over the lines of readline" : "for await";
  }
  if (ts.isAwaitExpression(node)) {
    const waited = withoutParens(node.expression);
    const type = checker.getTypeAtLocation(waited);
    if (type.flags & ts.TypeFlags.Any && !(ts.isCallExpression(waited) && promisedFile(waited))) {
      return "await of a value whose type is not known";
    }
    if (hasOwnThen(type)) return OWN_THEN;
    if (ts.findAncestor(node, ts.isFunctionLike) !== undefined || !isImported(node.getSourceFile())) return settled(node);
    return "await at the top level of an imported file";
  }
  if (!ts.isCallExpression(node) && !ts.isNewExpression(node)) return undefined;
  const callee = withoutParens(node.expression);
  if (isGlobalName(callee, "Promise")) return "new Promise";
  if (callee.kind === ts.SyntaxKind.ImportKeyword) return "import() of a file";
  if (ts.isPropertyAccessExpression(callee)) {
    if (isGlobalName(callee.expression, "Promise")) return `Promise.${callee.name.text}`;
    if (PROMISE_METHODS.has(callee.name.text) && makesPromise(callee.expression)) return handledPromise(node, callee) ?? settled(node);
    // It says how the program ends, not the runtime.
    const [event] = node.arguments ?? [];
    if (isProcessObject(callee.expression) && event && ts.isStringLiteralLike(event) && REJECTION_EVENTS.has(event.text)) {
      return `process.${callee.name.text} of ${event.text}`;
    }
  }
  if (ts.isNewExpression(node) && givenTypes(checker.getTypeAtLocation(node)).some(mentionsPromise)) return "a class of a type that gives a promise";
  if (resolvedDeclaration(node) === undefined && (node.arguments ?? []).some((a) => !ts.isSpreadElement(a) && givesPromise(a))) {
    return "a callback that gives a promise";
  }
  return makesPromise(node) ? unawaited(node) : undefined;
}

/** Notes that `node` waits, or is waited for: the prompt says there that this
 * is a plain call. */
function settled(node) {
  const file = relOf(node.getSourceFile());
  const { line } = spanOf(node);
  waits.set(`${file}:${line}`, { file, line });
  return undefined;
}

/** Whether `call` is one of a function of `fs/promises` that the runtime has. */
const promisedFile = (call) => callsPromisedFs(call) && fsFunctionName(call)?.endsWith("Sync") === true;

/** Whether the value of `e` is a promise, or may be one. */
const makesPromise = (e) => isPromise(checker.getTypeAtLocation(e)) || (ts.isCallExpression(withoutParens(e)) && callsPromisedFs(withoutParens(e)));

const OWN_THEN = "await of an object with a then of its own";
const hasOwnThen = (type) => !isPromise(type) && checker.getPropertyOfType(type, "then") !== undefined;
const PLAIN_EXPECTED = "an async function where a plain one is expected";

/** What `node` is when its type tells of a promise and the place it goes to
 * does not: `const run: () => void = f`, or a method that stands for one of
 * the parent class that gives `void`. What calls `run` cannot wait. */
function misplaced(node) {
  // What it gives on is looked at instead (`placesOf`), but only through
  // parentheses, as in `outermostChoice`: not in `n > 9 ? no : (n > 1 ? f : g)!`.
  let inner = node;
  while (ts.isParenthesizedExpression(inner)) inner = inner.expression;
  if (isChoice(inner) && outermostChoice(node) !== node) return undefined;
  const from = ts.isSpreadElement(node) ? node.expression : node;
  const places = ts.isClassElement(node) ? inheritedTypes(node) : ts.isExpression(node) || ts.isSpreadElement(node) ? placesOf(node) : [];
  const overloads = ts.isFunctionLike(node) && node.body ? (node.symbol?.declarations ?? []).filter((d) => ts.isFunctionLike(d) && !d.body) : [];
  if (places.length === 0 && overloads.length === 0) return undefined;
  const type = ts.isClassElement(node) ? checker.getTypeOfSymbol(node.symbol) : typeOnce(from);
  // An `async` function gives its caller the value of a promise it returns.
  const waits = returnedBy(node)?.async === true;
  if (waits && hasOwnThen(type)) return OWN_THEN;
  const given = waits && isPromise(type) ? promisedValue(type) : type;
  const returns = (fn) => checker.getReturnTypeOfSignature(checker.getSignatureFromDeclaration(fn));
  if (!places.some((place) => losesPromise(given, place)) && !overloads.some((fn) => losesPromise(returns(node), returns(fn)))) return undefined;
  if (isPromise(given)) return "a promise where a plain value is expected";
  const called = ts.isCallExpression(node.parent) || ts.isNewExpression(node.parent);
  return called ? "a callback that gives a promise" : PLAIN_EXPECTED;
}

/** What a promise of `type` gives. */
function promisedValue(type) {
  const promise = type.isUnionOrIntersection() ? type.types.find(isPromise) : type;
  return checker.getTypeArguments(promise)[0] ?? checker.getAnyType();
}

/** The function that gives its caller the value of `e`, and whether it is
 * `async`. */
function returnedBy(e) {
  const { parent } = e;
  const fn = ts.isReturnStatement(parent) ? ts.findAncestor(parent, ts.isFunctionLike) : ts.isArrowFunction(parent) && parent.body === e ? parent : undefined;
  return fn && { fn, async: hasModifier(fn, ts.SyntaxKind.AsyncKeyword) };
}

/** The type arguments that a project class and its parents have in `type`. */
function givenTypes(type) {
  const { symbol, target } = type;
  if (symbol === undefined || !(symbol.flags & ts.SymbolFlags.Class) || isLibraryType(type)) return [];
  const own = argumentsOfType(type).slice(0, target?.typeParameters?.length ?? 0);
  return [...own, ...(checker.getBaseTypes(type) ?? []).flatMap(givenTypes)];
}

/** The types the parent classes and interfaces have for `member`, there and
 * as they declare them. */
function inheritedTypes(member) {
  const name = member.name && checker.getSymbolAtLocation(member.name)?.name;
  if (name === undefined || !ts.isClassLike(member.parent)) return [];
  return (member.parent.heritageClauses ?? []).flatMap((c) => [...c.types]).flatMap((t) => {
    const inherited = checker.getPropertyOfType(checker.getTypeAtLocation(t), name);
    const declared = inherited?.valueDeclaration;
    return inherited === undefined ? [] : [checker.getTypeOfSymbol(inherited), ...(declared ? [checker.getTypeAtLocation(declared)] : [])];
  });
}

/** The type of `node`, asked for once: the checker works out that of a
 * literal anew each time, and each element of one asks for it. */
const typesOnce = new Map();
function typeOnce(node) {
  if (!typesOnce.has(node)) typesOnce.set(node, checker.getTypeAtLocation(node));
  return typesOnce.get(node);
}

/** Whether `e` is `a ? b : c`, `a || b`, `a && b` or `a ?? b`. */
const isChoice = (e) => ts.isConditionalExpression(e)
  || (ts.isBinaryExpression(e) && EITHER_SIDE.has(e.operatorToken.kind) && !ASSIGNMENTS.has(e.operatorToken.kind));

/** The outermost choice that may give the value of `e`, itself or through
 * others in it: `e` where there is none, `undefined` where the value is only
 * tested. Its type is made of all that they give; asking for the types of
 * those inside takes the cube of the length of a chain. */
function outermostChoice(e) {
  let choice = e;
  for (let at = e; ; at = at.parent) {
    const { parent } = at;
    if (isChoice(parent)) {
      // `a && b` has nothing of `a` but what is false.
      const tested = ts.isConditionalExpression(parent) ? parent.condition === at
        : parent.left === at && parent.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken;
      if (tested) return undefined;
      choice = parent;
    } else if (!ts.isParenthesizedExpression(parent)) return choice;
  }
}

/** The types of the place that the value of `e` goes to, where that place has
 * one of its own: here, and as it is declared (`() => T`). */
function placesOf(e) {
  const { parent } = e;
  const any = checker.getAnyType();
  const typeOf = typeOnce;
  if ((ts.isVariableDeclaration(parent) || ts.isPropertyDeclaration(parent) || ts.isParameter(parent) || ts.isBindingElement(parent))
    && parent.initializer === e) {
    const own = parent.type ? [checker.getTypeFromTypeNode(parent.type)] : ts.isIdentifier(parent.name) ? [typeOf(parent.name)] : [];
    return ts.isPropertyDeclaration(parent) ? [...own, ...inheritedTypes(parent)] : own;
  }
  const returned = returnedBy(e);
  if (returned !== undefined) {
    if (returned.fn.asteriskToken) return [checker.getContextualType(e) ?? any];
    const signature = checker.getSignatureFromDeclaration(returned.fn);
    const type = signature === undefined ? any : checker.getReturnTypeOfSignature(signature);
    return [returned.async && isPromise(type) ? promisedValue(type) : type];
  }
  if (ts.isYieldExpression(parent)) return [checker.getContextualType(e) ?? any];
  if (ts.isAsExpression(parent) || ts.isTypeAssertionExpression(parent)) {
    return ts.isConstTypeReference(parent.type) ? [] : [checker.getTypeFromTypeNode(parent.type)];
  }
  // One type for both sides: that of `ok ? f : () => {}` is `() => void`.
  if (isChoice(parent)) {
    const choice = outermostChoice(e);
    return choice === undefined ? [] : [typeOf(choice)];
  }
  if (ts.isBinaryExpression(parent) && EITHER_SIDE.has(parent.operatorToken.kind)) {
    if (parent.left === e) return [];
    const left = withoutParens(parent.left);
    if (ts.isArrayLiteralExpression(left) || ts.isObjectLiteralExpression(left)) return [any];
    const declared = checker.getSymbolAtLocation(ts.isPropertyAccessExpression(left) ? left.name : left)?.valueDeclaration;
    return declared === undefined ? [typeOf(left)] : [typeOf(left), typeOf(declared)];
  }
  if (ts.isArrayLiteralExpression(parent)) {
    if (isPattern(parent)) return [];
    const type = typeOf(parent);
    if (ts.isSpreadElement(e)) return [type];
    return [checker.isTupleType(type) ? checker.getTypeArguments(type)[parent.elements.indexOf(e)] ?? any : checker.getIndexTypeOfType(type, ts.IndexKind.Number) ?? any];
  }
  if (ts.isForOfStatement(parent)) return parent.expression === e && !ts.isVariableDeclarationList(parent.initializer) ? [any] : [];
  if ((ts.isCallExpression(parent) || ts.isNewExpression(parent)) && parent.arguments?.includes(e)) return argumentPlaces(parent, e);
  return [];
}

/** Whether `e`, an array or object literal, is assigned to. */
function isPattern(e) {
  let at = e;
  while (ts.isArrayLiteralExpression(at.parent) || ts.isObjectLiteralExpression(at.parent) || ts.isPropertyAssignment(at.parent)
    || ts.isSpreadElement(at.parent) || ts.isSpreadAssignment(at.parent)) at = at.parent;
  const { parent } = at;
  return (ts.isBinaryExpression(parent) && ASSIGNMENTS.has(parent.operatorToken.kind) && parent.left === at)
    || (ts.isForOfStatement(parent) && parent.initializer === at);
}

/** `placesOf` an argument of `call`. */
function argumentPlaces(call, e) {
  const any = checker.getAnyType();
  const signature = checker.getResolvedSignature(call);
  const decl = signature?.declaration;
  const index = call.arguments.indexOf(e);
  let name = withoutParens(call.expression);
  while (ts.isPropertyAccessExpression(name)) name = withoutParens(name.expression);
  // Nothing declares `console`.
  const undeclared = ts.isIdentifier(name) && checker.getSymbolAtLocation(name) === undefined;
  if (decl === undefined && !undeclared) return [any];
  if (undeclared || !isProjectFile(decl.getSourceFile())) {
    // A function is told of by the call (`asyncForm`). What only holds one
    // is not called by `Object.keys(commands)` and `console.log(store)`.
    if (undeclared || (!ts.isSpreadElement(e) && givesPromise(e))) return [];
    if (index > 0 && ts.isPropertyAccessExpression(call.expression) && call.expression.name.text === "assign" && isGlobalName(call.expression.expression, "Object")) return [any];
    const type = ts.isSpreadElement(e) ? undefined : parameterType(signature, index);
    return type === undefined || takesAnything(type) || type.flags & ts.TypeFlags.Instantiable ? [] : [type];
  }
  if (ts.isSpreadElement(e)) return [any];
  const declared = [...new Set([decl, withBody(decl)])].map((d) => parameterType(checker.getSignatureFromDeclaration(d), index));
  return [parameterType(signature, index), ...declared].filter((t) => t !== undefined);
}

/** The type of the argument at `index` of a call of `signature`. */
function parameterType(signature, index) {
  const { parameters } = signature;
  const last = parameters.at(-1);
  const rest = last?.valueDeclaration !== undefined && ts.isParameter(last.valueDeclaration) && last.valueDeclaration.dotDotDotToken !== undefined;
  if (!rest || index < parameters.length - 1) return parameters[index] && checker.getTypeOfSymbol(parameters[index]);
  const type = checker.getTypeOfSymbol(last);
  if (checker.isTupleType(type)) return checker.getTypeArguments(type)[index - parameters.length + 1];
  return checker.getIndexTypeOfType(type, ts.IndexKind.Number) ?? checker.getAnyType();
}

/** Whether `type` is an interface or a class of the library, known by its
 * name and its type arguments. */
function isLibraryType(type) {
  const { symbol } = type;
  const file = symbol && symbol.flags & (ts.SymbolFlags.Interface | ts.SymbolFlags.Class) ? declarationOf(symbol)?.getSourceFile() : undefined;
  return file !== undefined && (isLibFile(file) || isNodeFile(file));
}
const argumentsOfType = (type) => (type.objectFlags & ts.ObjectFlags.Reference ? checker.getTypeArguments(type) : []);
const signaturesOf = (type) => [ts.SignatureKind.Call, ts.SignatureKind.Construct].map((kind) => checker.getSignaturesOfType(type, kind));

/** Whether a promise is `type`, or a part of it, or what a function in it
 * takes or gives. It counts as one when it has more than `MOST_TYPES` parts,
 * or parts that hold ever larger versions of themselves (`Filter<T>` with a
 * `Filter<WithId<T>>` in it): those have no end. Not for an array in an array
 * in an array: only a type of the project can go on for ever. */
const MOST_TYPES = 5000;
const promising = new Map();
function mentionsPromise(type) {
  if (promising.has(type)) return promising.get(type);
  const parts = (t) => {
    if (t.isUnionOrIntersection()) return t.types;
    if (t.flags & ts.TypeFlags.Instantiable) return [checker.getBaseConstraintOfType(t)];
    if (!(t.flags & ts.TypeFlags.Object)) return [];
    if (isLibraryType(t)) return argumentsOfType(t);
    return [
      ...signaturesOf(t).flat().flatMap((s) => [checker.getReturnTypeOfSignature(s), ...s.parameters.map((p) => checker.getTypeOfSymbol(p))]),
      ...checker.getPropertiesOfType(t).map((p) => checker.getTypeOfSymbol(p)), ...checker.getIndexInfosOfType(t).map((info) => info.type),
    ];
  };
  // Each type, with the one it is a part of.
  const seen = new Map([[type, undefined]]);
  const nested = (t) => {
    const name = isLibraryType(t) ? undefined : t.aliasSymbol ?? t.symbol;
    let versions = 0;
    for (let of = seen.get(t); name !== undefined && of !== undefined; of = seen.get(of)) if ((of.aliasSymbol ?? of.symbol) === name) versions += 1;
    return versions > 3;
  };
  for (const t of seen.keys()) {
    if (promising.get(t) === false) continue;
    if (promising.get(t) || isPromise(t) || seen.size > MOST_TYPES || nested(t)) {
      promising.set(type, true);
      return true;
    }
    for (const part of parts(t)) if (part !== undefined && !seen.has(part)) seen.set(part, t);
  }
  for (const t of seen.keys()) promising.set(t, false);
  return false;
}

/** Whether `type` is `any`, `unknown`, `object` or `{}`. */
function takesAnything(type) {
  if (type.flags & (ts.TypeFlags.AnyOrUnknown | ts.TypeFlags.NonPrimitive)) return true;
  return (type.flags & ts.TypeFlags.Object) !== 0 && checker.getPropertiesOfType(type).length === 0
    && checker.getIndexInfosOfType(type).length === 0 && signaturesOf(type).flat().length === 0;
}

/** Whether a value of type `from` is or gives a promise that `to`, the type
 * of the place it goes to, does not tell of. A place that takes anything
 * tells of nothing. Types so deep or so large that this looks no further
 * count as one that does not. */
const DEEPEST = 20;
const MOST_PAIRS = 1000;
const typeNumbers = new Map();
const numberOf = (type) => typeNumbers.get(type) ?? typeNumbers.set(type, typeNumbers.size).get(type);
function losesPromise(from, to, asked = new Set(), depth = 0) {
  if (from === to || (!mentionsPromise(from) && !mentionsPromise(to))) return false;
  if (depth > DEEPEST) return true;
  const lost = (a, b) => losesPromise(a, b, asked, depth + 1);
  if (from.flags & ts.TypeFlags.Instantiable) {
    const bound = checker.getBaseConstraintOfType(from);
    return bound !== undefined && bound !== from && lost(bound, to);
  }
  if (from.isUnion()) return from.types.some((t) => lost(t, to));
  if (!(from.flags & (ts.TypeFlags.Object | ts.TypeFlags.Intersection))) return false;
  if (takesAnything(to)) return mentionsPromise(from);
  if (to.flags & ts.TypeFlags.Instantiable) {
    // `T extends string ? void : Promise<void>` is `void` to some callers.
    const bound = to.flags & ts.TypeFlags.TypeParameter ? checker.getBaseConstraintOfType(to) : undefined;
    return bound === undefined || bound === to ? mentionsPromise(from) : lost(from, bound);
  }
  if (to.isUnion()) {
    const takes = to.types.filter((t) => checker.isTypeAssignableTo(from, t));
    return (takes.length > 0 ? takes : to.types).every((t) => lost(from, t));
  }
  if (isPromise(from)) return !isPromise(to) || lost(promisedValue(from), promisedValue(to));
  if (isPromise(to)) return mentionsPromise(from);
  // What it gives is thrown away (`() => void`), or it is no value at all.
  if (!(to.flags & (ts.TypeFlags.Object | ts.TypeFlags.Intersection))) return false;
  const pair = `${numberOf(from)} ${numberOf(to)}`;
  if (asked.has(pair)) return false;
  if (asked.add(pair).size > MOST_PAIRS) return true;
  const typeOf = (symbol) => checker.getTypeOfSymbol(symbol);
  if (isLibraryType(to)) {
    const [given, taken] = [argumentsOfType(from), argumentsOfType(to)];
    const list = checker.isArrayType(from) || checker.isTupleType(from);
    if (from.symbol === to.symbol || (isLibraryType(from) && given.length === taken.length)) return given.some((t, i) => lost(t, taken[i] ?? to));
    if (list && taken.length > 0) return given.some((t) => lost(t, taken[0]));
    if (taken.length > 0 || to.symbol.name === "Function" || to.symbol.name === "Object") return mentionsPromise(from);
  }
  if (checker.isTupleType(to)) {
    const taken = argumentsOfType(to);
    return argumentsOfType(from).some((t, i) => lost(t, taken[i] ?? taken.at(-1) ?? checker.getAnyType()));
  }
  const own = checker.getPropertiesOfType(from);
  const taken = checker.getPropertiesOfType(to);
  const [signatures, indexes] = [signaturesOf(to), checker.getIndexInfosOfType(to)];
  const known = checker.getIndexInfosOfType(from).map((info) => info.type);
  return signaturesOf(from).some((given, kind) => given.some((a) => signatures[kind].some((b) => signatureLoses(a, b, lost))))
    || taken.some((p) => {
      const same = checker.getPropertyOfType(from, p.name);
      return (same === undefined ? known : [typeOf(same)]).some((t) => lost(t, typeOf(p)));
    })
    || indexes.some(({ type }) => [...own.map(typeOf), ...known].some((t) => lost(t, type)));
}

/** `losesPromise` for a function called by the signature `to`, which gives
 * `from` its arguments. */
function signatureLoses(from, to, lost) {
  if (lost(checker.getReturnTypeOfSignature(from), checker.getReturnTypeOfSignature(to))) return true;
  return to.parameters.some((p, i) => {
    const taken = parameterType(from, i);
    const given = parameterType(to, i);
    return taken !== undefined && given !== undefined && lost(given, taken);
  });
}

/** Whether another file runs `file` before itself. `import { type Row }`
 * does, `import type { Row }` does not. */
const importedFiles = new Set(files.flatMap((rel) => (program.getSourceFile(path.join(root, rel))?.statements ?? [])
  .filter((s) => (ts.isImportDeclaration(s) && !s.importClause?.isTypeOnly) || (ts.isExportDeclaration(s) && !s.isTypeOnly))
  .filter((s) => s.moduleSpecifier?.text.startsWith("."))
  .map((s) => resolveImport(path.relative(root, path.resolve(root, path.dirname(rel), s.moduleSpecifier.text)).split(path.sep).join("/")))));
const isImported = (file) => importedFiles.has(relOf(file));

/** Whether `e` is an interface of `node:readline`, or the name of one. */
function readsLines(e) {
  e = withoutParens(e);
  if (ts.isIdentifier(e)) {
    const decl = declarationOf(namedSymbol(e));
    e = decl && ts.isVariableDeclaration(decl) && decl.initializer ? withoutParens(decl.initializer) : e;
  }
  if (!ts.isCallExpression(e)) return false;
  const callee = withoutParens(e.expression);
  return (ts.isPropertyAccessExpression(callee) ? callee.name.text : callee.text) === "createInterface";
}

/** Whether `call` is `f().catch(h)`, which has the value of `f()`. */
const handlesRejection = (call) => ts.isPropertyAccessExpression(call.expression) && call.expression.name.text === "catch" && makesPromise(call.expression.expression);

/** What `call`, `f().catch(h)`, is. Awaited, or at the end of the program,
 * it is a `try` around `f()` when `f` is `async`: what another function
 * throws before it gives its promise does not come to `h`. */
function handledPromise(call, callee) {
  const name = `Promise.prototype.${callee.name.text}`;
  const from = withoutParens(callee.expression);
  if (callee.name.text !== "catch" || call.arguments.length !== 1 || !ts.isCallExpression(from)
    || givesPromise(call.arguments[0]) || unawaited(call) !== undefined) return name;
  const direct = withoutParens(from.expression);
  if (promisedFile(from)) return undefined;
  const called = ts.isFunctionLike(direct) ? direct : resolvedDeclaration(from);
  if (called === undefined || !ts.isFunctionLike(called)) return name;
  return hasModifier(called, ts.SyntaxKind.AsyncKeyword) ? undefined : `${name} of a function that is not async`;
}

/** What becomes of the promise that `call` gives when nothing waits for it
 * where it is made: `undefined` for `await f()`, for a function that hands
 * it on to its own caller, and for the last thing the program does. */
function unawaited(call) {
  let at = call;
  let { parent } = at;
  let dropped = false;
  const passesOn = () => withoutParens(parent) !== parent || ts.isVoidExpression(parent)
    || (ts.isConditionalExpression(parent) && parent.condition !== at)
    || (ts.isBinaryExpression(parent) && EITHER_SIDE.has(parent.operatorToken.kind) && !ASSIGNMENTS.has(parent.operatorToken.kind) && parent.right === at);
  while (passesOn()) {
    dropped ||= ts.isVoidExpression(parent);
    [at, parent] = [parent, parent.parent];
  }
  // `() => void f()` gives `undefined`.
  if (dropped && !ts.isExpressionStatement(parent)) return "a call that nothing waits for";
  // A promise is never `null` or `false`: `f() || g()` does not call `g`.
  if (ts.isBinaryExpression(parent) && EITHER_SIDE.has(parent.operatorToken.kind)) return "a promise kept for later";
  if (ts.isAwaitExpression(parent)) return undefined;
  if (ts.isReturnStatement(parent)) {
    // `try { return f(); } catch { .. }` does not catch what `f` rejects, and
    // `finally` runs before `f` is over, also after a `catch` that returns.
    const around = ts.findAncestor(parent, (n) => ts.isFunctionLike(n) || (ts.isTryStatement(n.parent) && n.parent.tryBlock === n)
      || (ts.isCatchClause(n) && n.parent.finallyBlock !== undefined));
    return around === undefined || ts.isFunctionLike(around) ? undefined : "a promise returned out of a try";
  }
  if (ts.isArrowFunction(parent)) return undefined;
  // `f().catch(h)` and `Promise.all([f(), g()])` tell of it themselves.
  if (ts.isPropertyAccessExpression(parent) && PROMISE_METHODS.has(parent.name.text)) return undefined;
  const given = ts.isArrayLiteralExpression(parent) ? parent.parent : parent;
  if (ts.isCallExpression(given) && ts.isPropertyAccessExpression(given.expression)
    && isGlobalName(given.expression.expression, "Promise")) return undefined;
  if (!ts.isExpressionStatement(parent)) return "a promise kept for later";
  if (!endsProgram(parent)) return "a call that nothing waits for";
  // `f().catch(h)` handles what `f` rejects.
  if (!(ts.isPropertyAccessExpression(call.expression) && PROMISE_METHODS.has(call.expression.name.text))) unhandled = true;
  return settled(call);
}

/** Whether nothing of the program runs after `statement`: it is the last one
 * at the top level of a file that no other one imports, maybe in an `if`
 * there. */
function endsProgram(statement) {
  let at = statement;
  while (!ts.isSourceFile(at.parent)) {
    const { parent } = at;
    if (ts.isBlock(parent) && !ts.isFunctionLike(parent.parent) && !ts.isTryStatement(parent.parent)) {
      if (parent.statements.at(-1) !== at) return false;
    } else if (!ts.isIfStatement(parent)) return false;
    at = parent;
  }
  const file = at.parent;
  const runs = (s) => !(ts.isFunctionDeclaration(s) || ts.isInterfaceDeclaration(s) || ts.isTypeAliasDeclaration(s)
    || ts.isExportDeclaration(s) || ts.isImportDeclaration(s) || s.kind === ts.SyntaxKind.EmptyStatement);
  return !file.statements.slice(file.statements.indexOf(at) + 1).some(runs) && !isImported(file);
}

/** Text functions whose result depends on ICU's locale and Unicode data
 * (issue #51): but for the calls `runtimeLocaleCall` names, the runtime has
 * none of them, and the model's stand-in differs from Node (`localeCompare`
 * order of accents, compatibility jamo and full-width letters;
 * `normalize("NFKC")` of circled digits, ligatures, conjoining jamo).
 * `LOCALE_OUTSIDE_V1 (<what>)`, read like local time: a stop where the entry
 * point reaches it, a note elsewhere. */
const LOCALE_OUTSIDE_V1 = "locale or Unicode data function outside the v1 range";

/** A use of a class that would go another way in Rust without a word (issue
 * #156), read like local time: a stop where the entry point reaches it, a
 * note elsewhere. `CLASS_USE_OUTSIDE_V1 (<why>)`. */
const CLASS_USE_OUTSIDE_V1 = "class use outside the v1 range";

/** A name the program reads and only declares (issue #265), listed as local
 * time is: `DECLARED_WITHOUT_VALUE (<name>)`. */
const DECLARED_WITHOUT_VALUE = "name declared without a value";
const RUNTIME_GLOBALS = new Set(["process", "console"]);

/** Whether the name `id` in an expression is one the project only declares,
 * and the runtime does not have it. */
function readsDeclaredOnly(id) {
  if (RUNTIME_GLOBALS.has(id.text)) return false;
  const { parent } = id;
  const symbol = namedSymbol(id);
  if (symbol === undefined) {
    // Nor has a member of an `any` value a symbol.
    const isMember = (ts.isPropertyAccessExpression(parent) && parent.name === id) || (ts.isBindingElement(parent) && parent.propertyName === id);
    return !isMember && declaredGlobals.has(id.text);
  }
  const decl = symbol.valueDeclaration;
  if (decl === undefined || ts.isSourceFile(decl)) return false;
  // The checker knows a `.d.ts` file that a `/// <reference path>` names.
  const file = decl.getSourceFile();
  if (!isProjectFile(file) && !declarationFiles.includes(file.fileName)) return false;
  // Not `name` of `Host.name`: `Host` is the name that is read.
  let statement = decl;
  while (ts.isBindingElement(statement)) statement = statement.parent.parent;
  if (ts.isVariableDeclaration(statement)) statement = statement.parent.parent;
  return isAmbient(statement) || (ts.isModuleBlock(statement.parent) && isGlobalBlock(statement.parent.parent));
}
const LOCALE_METHODS = new Set([
  "localeCompare", "normalize", "toLocaleString", "toLocaleDateString", "toLocaleTimeString",
  "toLocaleUpperCase", "toLocaleLowerCase",
]);

/** What a `localeCompare` option may be: the runtime does these exactly. */
const COMPARE_OPTIONS = {
  numeric: (e) => e.kind === ts.SyntaxKind.TrueKeyword || e.kind === ts.SyntaxKind.FalseKeyword,
  sensitivity: (e) => ts.isStringLiteral(e) && ["base", "accent", "variant"].includes(e.text),
};
/** Fraction digits may be any number: the runtime checks them as Node does. */
const FORMAT_OPTIONS = { minimumFractionDigits: isNumber, maximumFractionDigits: isNumber };

/** Whether `e` is always a number (or `undefined`, an option left out). */
function isNumber(e) {
  const type = checker.getTypeAtLocation(e);
  return (type.isUnion() ? type.types : [type])
    .every((t) => (t.flags & (ts.TypeFlags.NumberLike | ts.TypeFlags.Undefined)) !== 0);
}

/** Whether an argument is left out: not there, or `undefined`. */
const absent = (e) => e === undefined || (ts.isIdentifier(e) && e.text === "undefined");

/** Whether the locale and options arguments `args` are ones the runtime
 * does: no locale (Node then takes the machine's, `en-US` in the cases'
 * environment, `docs/convert.md`; `localeUse` has a note on it), `undefined`,
 * `"en"` or `"en-US"`, and an object written in place with `options` only. */
function enUsArguments(args, options) {
  const [locale, opts, ...rest] = args;
  if (rest.length > 0 || !(absent(locale) || (ts.isStringLiteral(locale) && ["en", "en-US"].includes(locale.text)))) return false;
  if (absent(opts)) return true;
  return ts.isObjectLiteralExpression(opts) && opts.properties.every((p) => {
    if (!ts.isPropertyAssignment(p) && !ts.isShorthandPropertyAssignment(p)) return false;
    const allowed = Object.hasOwn(options, p.name.text) ? options[p.name.text] : undefined;
    return allowed !== undefined && allowed(ts.isPropertyAssignment(p) ? p.initializer : p.name);
  });
}

/** Whether the runtime has this call with Node's answer (issue #183):
 * `a.localeCompare(b)` (`js::locale_compare`), `n.toLocaleString()` of a
 * number and `new Intl.NumberFormat("en-US", ..).format(n)`
 * (`js::to_locale_string`), with the arguments `enUsArguments` takes.
 * `localeCompare` stops the program at a character it does not know. */
function runtimeLocaleCall(node) {
  if (!ts.isPropertyAccessExpression(node.expression)) return false;
  if (ts.isNewExpression(node)) {
    const format = node.parent;
    const call = format.parent;
    return node.expression.name.text === "NumberFormat"
      && ts.isPropertyAccessExpression(format) && format.name.text === "format"
      && ts.isCallExpression(call) && call.expression === format && call.arguments.length === 1
      && isNumber(call.arguments[0]) && enUsArguments(node.arguments ?? [], FORMAT_OPTIONS);
  }
  const { name, expression: receiver } = node.expression;
  if (name.text === "localeCompare") {
    return node.arguments.length > 0 && !ts.isSpreadElement(node.arguments[0])
      && enUsArguments(node.arguments.slice(1), COMPARE_OPTIONS);
  }
  return name.text === "toLocaleString" && isNumber(receiver) && enUsArguments(node.arguments, FORMAT_OPTIONS);
}

/** The name of `localeCompare`, `normalize`, `toLocale*` of a library type
 * (not a project method of the same name), or of any use of the global
 * `Intl` (`new Intl.Collator(..)`, `Intl.DateTimeFormat(..).format(d)`), and
 * whether the call is one the runtime has but names no locale (`enUs`: the
 * original follows the machine's); else undefined, as for a call the runtime
 * has that names one. `Date`'s `toLocale*String` is local time first. */
function localeUse(node) {
  const use = (name, locale) => {
    if (!runtimeLocaleCall(node)) return { name };
    return absent(locale) ? { name, enUs: true } : undefined;
  };
  if (!ts.isCallExpression(node) && !ts.isNewExpression(node)) return undefined;
  let root = node.expression;
  let first;
  while (ts.isPropertyAccessExpression(root) || ts.isCallExpression(root) || ts.isParenthesizedExpression(root)) {
    if (ts.isPropertyAccessExpression(root)) first = root.name.text;
    root = root.expression;
  }
  if (ts.isIdentifier(root) && root.text === "Intl") {
    const decl = declarationOf(checker.getSymbolAtLocation(root));
    if (decl === undefined || !isProjectFile(decl.getSourceFile())) {
      return use(first ? `Intl.${first}` : "Intl", node.arguments?.[0]);
    }
  }
  const callee = node.expression;
  if (!ts.isCallExpression(node) || !ts.isPropertyAccessExpression(callee) || !LOCALE_METHODS.has(callee.name.text)) {
    return undefined;
  }
  const name = callee.name.text;
  const locale = node.arguments[name === "localeCompare" ? 1 : 0];
  const decls = checker.getSymbolAtLocation(callee.name)?.declarations ?? [];
  if (decls.length === 0) {
    // On an `any` or `unknown` value (`JSON.parse` output) the checker
    // has no declaration: unknown is treated as the library's, as the
    // file-mode rules do (stop rather than let the model approximate).
    const receiver = checker.getTypeAtLocation(callee.expression);
    return receiver.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown) ? use(name, locale) : undefined;
  }
  return decls.every((d) => isLibFile(d.getSourceFile())) ? use(name, locale) : undefined;
}

/** The name of the `node:fs` (or `fs`) function `call` calls: imported by
 * name, read from the module's default or namespace import (`fs.mkdirSync`),
 * or a `const` taken from either (`const { mkdirSync: mk } = fs`, `const w =
 * fs.writeFileSync`, issue #43); else undefined. */
function fsFunctionName(call) {
  return fsFunctionOf(call.expression);
}

/** How many `const` aliases [`fsFunctionOf`] follows. */
const FS_ALIAS_DEPTH = 8;

function fsFunctionOf(callee) {
  let step = fsFunctionStep(callee);
  for (let depth = 0; step.next !== undefined; depth++) {
    if (depth === FS_ALIAS_DEPTH) {
      // A longer chain that ends at an fs write function cannot be
      // recorded: it stops the conversion (issue #47). The rest of the
      // chain is walked once per declaration.
      const seen = new Set();
      while (step.next !== undefined && !seen.has(step.decl)) {
        seen.add(step.decl);
        step = fsFunctionStep(step.next);
      }
      if (step.name !== undefined && MODE_CALLS.has(step.name)) {
        markFileOperationOnce(callee, `${step.name} through more than ${FS_ALIAS_DEPTH} aliases`);
      }
      return undefined;
    }
    step = fsFunctionStep(step.next);
  }
  return step.name;
}

/** One step of [`fsFunctionOf`]: `{ name }` where `callee` names an fs
 * function (or nothing), `{ next, decl }` where it is a `const` alias. */
function fsFunctionStep(callee) {
  callee = bare(callee);
  if (ts.isPropertyAccessExpression(callee)) {
    return { name: fsModule(callee.expression) ? promisedName(callee.name.text, givesPromises(callee.expression)) : undefined };
  }
  if (!ts.isIdentifier(callee)) return {};
  const symbol = checker.getSymbolAtLocation(callee);
  const decl = declarationOf(symbol);
  if (!decl) return {};
  if (ts.isImportSpecifier(decl)) {
    if (fsImport(decl)) return { name: promisedName((decl.propertyName ?? decl.name).text, givesPromises(decl)) };
    // From a project module (issue #47): what it re-exports from fs
    // (`export { writeFileSync as save } from "node:fs"`), or the `const`
    // it exports (`export const save = fs.writeFileSync`).
    const reexported = reexportedFsName(symbol);
    if (reexported !== undefined) return { name: reexported };
    const target = targetSymbol(symbol)?.valueDeclaration;
    if (target !== undefined && target !== decl && ts.isVariableDeclaration(target)) return fsFunctionStep(target.name);
    return {};
  }
  if (ts.isBindingElement(decl) && ts.isObjectBindingPattern(decl.parent) && ts.isVariableDeclaration(decl.parent.parent)) {
    const key = decl.propertyName ?? decl.name;
    const from = decl.parent.parent.initializer;
    return { name: ts.isIdentifier(key) && from !== undefined && fsModule(from) ? promisedName(key.text, givesPromises(from)) : undefined };
  }
  if (ts.isVariableDeclaration(decl) && decl.initializer !== undefined && ts.isVariableDeclarationList(decl.parent)
    && (decl.parent.flags & ts.NodeFlags.Const) !== 0) {
    return { next: decl.initializer, decl };
  }
  return {};
}

/** The `node:fs` function an imported name stands for through project
 * re-exports: an `export { x as y } from "node:fs"`, or an `export { y }`
 * of a name the module imported from fs, at most 8 modules deep. */
function reexportedFsName(symbol) {
  for (let i = 0; symbol !== undefined && i < FS_ALIAS_DEPTH; i++) {
    for (const d of symbol.declarations ?? []) {
      if (ts.isImportSpecifier(d) && fsImport(d)) return promisedName((d.propertyName ?? d.name).text, givesPromises(d));
      const from = ts.isExportSpecifier(d) ? d.parent.parent.moduleSpecifier : undefined;
      if (from !== undefined && ts.isStringLiteral(from) && THROWING_MODULES.has(from.text)) return promisedName((d.propertyName ?? d.name).text, PROMISING_MODULES.has(from.text));
    }
    if ((symbol.flags & ts.SymbolFlags.Alias) === 0) return undefined;
    symbol = checker.getImmediateAliasedSymbol(symbol);
  }
  return undefined;
}

/** `decl` is part of an import of `node:fs` or `fs`, also `import fs =
 * require("fs")`. */
function fsImport(decl) {
  return THROWING_MODULES.has(moduleImported(decl));
}

/** The name of the module that `decl` is part of an import of. */
function moduleImported(decl) {
  const importDecl = ts.findAncestor(decl, (at) => ts.isImportDeclaration(at) || ts.isImportEqualsDeclaration(at));
  return importDecl && (importDecl.moduleSpecifier ?? requiredBy(importDecl))?.text;
}

/** `e` names an import of `node:fs` or `fs` (its default or namespace
 * import, `fs` in `fs.mkdirSync`), or is `require("fs")` or a `const` set
 * to it. */
function fsModule(e) {
  e = bare(e);
  if (ts.isCallExpression(e)) {
    const [from] = e.arguments;
    return isGlobalName(e.expression, "require") && from !== undefined && ts.isStringLiteralLike(from) && THROWING_MODULES.has(from.text);
  }
  // `fs.promises`
  if (ts.isPropertyAccessExpression(e)) return e.name.text === "promises" && fsModule(e.expression);
  if (!ts.isIdentifier(e)) return false;
  const decl = declarationOf(checker.getSymbolAtLocation(e));
  if (decl === undefined) return false;
  const value = ts.isVariableDeclaration(decl) && (decl.parent.flags & ts.NodeFlags.Const) !== 0 && decl.initializer !== undefined
    ? bare(decl.initializer) : undefined;
  return fsImport(decl) || (value !== undefined && ts.isCallExpression(value) && fsModule(value));
}

/** Whether `of`, an fs module or a name imported from one, is of
 * `fs/promises`: that module, or `promises` of `fs`. */
function givesPromises(of) {
  if (!ts.isImportSpecifier(of)) {
    of = bare(of);
    if (ts.isPropertyAccessExpression(of)) return of.name.text === "promises";
    // `require("fs/promises")`, also through a `const`
    if (ts.isCallExpression(of)) return PROMISING_MODULES.has(of.arguments[0].text);
    of = declarationOf(checker.getSymbolAtLocation(of));
    if (ts.isVariableDeclaration(of)) return givesPromises(of.initializer);
  }
  if (ts.isImportSpecifier(of) && (of.propertyName ?? of.name).text === "promises") return true;
  return PROMISING_MODULES.has(moduleImported(of));
}

/** Whether `call` is one of a function of `fs/promises`, whose type a project
 * without `@types/node` does not have. */
function callsPromisedFs(call) {
  const callee = bare(call.expression);
  if (ts.isPropertyAccessExpression(callee)) return fsModule(callee.expression) && givesPromises(callee.expression);
  const decl = ts.isIdentifier(callee) ? declarationOf(checker.getSymbolAtLocation(callee)) : undefined;
  return decl !== undefined && ts.isImportSpecifier(decl) && fsImport(decl) && givesPromises(decl);
}

/** A `const` at the top of a module whose value is not a function. */
function isModuleConst(decl) {
  return decl !== undefined && ts.isVariableDeclaration(decl) && ts.isIdentifier(decl.name)
    && ts.isVariableDeclarationList(decl.parent) && (decl.parent.flags & ts.NodeFlags.Const) !== 0
    && ts.isVariableStatement(decl.parent.parent) && ts.isSourceFile(decl.parent.parent.parent)
    && !(decl.initializer && (ts.isArrowFunction(decl.initializer) || ts.isFunctionExpression(decl.initializer)));
}

/** The symbol an import names (`import { rooms as all }` gives `rooms`). */
function targetSymbol(symbol) {
  if (symbol !== undefined && (symbol.flags & ts.SymbolFlags.Alias) !== 0) {
    const target = checker.getAliasedSymbol(symbol);
    if (target !== undefined && target !== checker.unknownSymbol) return target;
  }
  return symbol;
}

/** Array methods whose callback gets an accumulator first, not an element. */
const ACCUMULATING_METHODS = new Set(["reduce", "reduceRight"]);
/** Methods that return a new array (or iterator) of the receiver's
 * elements: changing that array leaves the receiver as it was, changing
 * one of its elements does not. */
const COPYING_METHODS = new Set([
  "filter", "map", "flatMap", "flat", "slice", "concat", "toSorted", "toReversed", "toSpliced", "with",
  "keys", "values", "entries",
]);
/** Those of them whose array has what the callback gives for each element. */
const MAPPING_METHODS = new Set(["map", "flatMap"]);
/** Methods of arrays, `Map` and `Set` that call their first argument before
 * they return. Others (`push`, `set`, `add`) keep it for later. */
const CALLING_METHODS = new Set([
  "forEach", "map", "flatMap", "filter", "find", "findIndex", "findLast", "findLastIndex", "some", "every",
  "reduce", "reduceRight", "sort", "toSorted",
]);
/** Operators whose value is one of their sides, or was just put in the left
 * one (`return (made ??= new Store())`). */
const EITHER_SIDE = new Set([
  ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken, ts.SyntaxKind.AmpersandAmpersandToken,
  ts.SyntaxKind.EqualsToken, ts.SyntaxKind.QuestionQuestionEqualsToken, ts.SyntaxKind.BarBarEqualsToken,
  ts.SyntaxKind.AmpersandAmpersandEqualsToken,
]);
/** Methods that give their receiver itself. */
const SAME_METHODS = new Set(["sort", "reverse", "fill", "copyWithin", "set", "add"]);
const UNCHANGEABLE = ts.TypeFlags.StringLike | ts.TypeFlags.NumberLike | ts.TypeFlags.BooleanLike
  | ts.TypeFlags.BigIntLike | ts.TypeFlags.ESSymbolLike | ts.TypeFlags.Null | ts.TypeFlags.Undefined
  | ts.TypeFlags.Void;

/** A value nothing can change in place (a string, number, boolean, ...,
 * or a union of those): what a method gives from it (`line.split(" ")`)
 * is a new value, not a part of it. */
function unchangeable(type) {
  if (type.isUnion()) return type.types.every(unchangeable);
  return (type.flags & UNCHANGEABLE) !== 0;
}

/** The variable the name `id` reads: in `{ rows }` the variable, not the
 * property the checker gives for the same node. */
function namedSymbol(id) {
  const symbol = ts.isShorthandPropertyAssignment(id.parent) && id.parent.name === id
    ? checker.getShorthandAssignmentValueSymbol(id.parent) : checker.getSymbolAtLocation(id);
  return targetSymbol(symbol);
}

/** The name an expression starts at: `rows` of `rows[0].cells.at(1)`. */
function rootName(e) {
  e = bare(e);
  while (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e) || ts.isCallExpression(e)) e = bare(e.expression);
  return ts.isIdentifier(e) ? e : undefined;
}

/** Whether a call or `new` that runs no unit does nothing but give a value
 * (issue #155): the language's own functions but `Math.random`, a project
 * class with nothing to run, and a function held by a parameter or a local
 * name (`runsGiven` tells of those). Anything else (`console`, `process`,
 * `node:fs`) may read or change what is outside the program. */
function onlyGivesValue(call) {
  const callee = bare(call.expression);
  if (ts.isNewExpression(call)) {
    const cls = ts.isIdentifier(callee) ? declarationOf(namedSymbol(callee)) : undefined;
    if (cls && ts.isClassDeclaration(cls) && isProjectFile(cls.getSourceFile())) return true;
  }
  if (callee.kind === ts.SyntaxKind.SuperKeyword) return true;
  // `xs.forEach(console.log)`
  if ((call.arguments ?? []).some((a) => ts.isPropertyAccessExpression(a) && isGlobalName(a.expression, "console"))) return false;
  const made = checker.getResolvedSignature(call)?.declaration;
  if (made === undefined) return false;
  // Of what the runtime has of Node only `process.argv.slice(..)`, whatever
  // name it is called through (`const { stdout } = process; stdout.write(..)`).
  if (isNodeFile(made.getSourceFile())) return made.name.text === "slice";
  // `Math.random`, also of `const { random } = Math`.
  if (isLibFile(made.getSourceFile())) return !(made.name?.text === "random" && made.parent.name?.text === "Math");
  return callsLocalName(callee);
}

/** Whether `callee` starts at a parameter or a local name of a function. */
function callsLocalName(callee) {
  const root = rootName(callee);
  const decl = root && declarationOf(namedSymbol(root));
  return decl !== undefined && isProjectFile(decl.getSourceFile()) && ts.findAncestor(decl, ts.isFunctionLike) !== undefined;
}

/** Whether a call that runs no unit runs a function that was written
 * elsewhere, which the call does not name: one held by a parameter or a
 * local name (`h()` of `const h = table[name]`), or one passed on as a value
 * (`xs.map(printer.print)`). */
function runsGiven(call) {
  // `text.split(..)` and `xs.map(Number)` run the language's own.
  const isOwn = (signature) => !isLibFile(signature?.declaration?.getSourceFile());
  const isFunction = (e) => checker.getNonNullableType(checker.getTypeAtLocation(e)).getCallSignatures().some(isOwn);
  return (callsLocalName(bare(call.expression)) && isOwn(checker.getResolvedSignature(call)))
    || (call.arguments ?? []).some((a) => !ts.isArrowFunction(a) && !ts.isFunctionExpression(a) && !ts.isSpreadElement(a) && isFunction(a));
}

/** The methods of its own object whose value a method hands on (`return
 * this.add(x)`), when each `return` of it gives `this`, `null`, `undefined`
 * or such a call; undefined when one gives anything else or none gives
 * `this`. */
function handedOnThis(method) {
  if (hasModifier(method, ts.SyntaxKind.StaticKeyword) || method.asteriskToken || method.body === undefined) return undefined;
  const calls = [];
  let gives = false;
  const add = (e) => {
    e = bare(e);
    if (ts.isConditionalExpression(e)) return add(e.whenTrue) && add(e.whenFalse);
    if (isNoValue(e)) return true;
    // `this.add(a).add(b)`: `this` when each method of the chain gives it.
    while (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) {
      const called = withBody(checker.getResolvedSignature(e)?.declaration);
      if (called === undefined || !ts.isMethodDeclaration(called) || !isProjectFile(called.getSourceFile())) return false;
      calls.push(called);
      e = bare(e.expression.expression);
    }
    gives = true;
    return e.kind === ts.SyntaxKind.ThisKeyword || e.kind === ts.SyntaxKind.SuperKeyword;
  };
  const visit = (node) => {
    if (ts.isReturnStatement(node)) return node.expression === undefined || add(node.expression);
    if (ts.isFunctionLike(node) || ts.isClassLike(node)) return true;
    return !ts.forEachChild(node, (child) => !visit(child));
  };
  return visit(method.body) && gives ? calls : undefined;
}

/** Whether a method gives back the object it is called on and nothing else
 * but `undefined` or `null` (issue #156), by its `return` statements. Its
 * type does not say so: `plus(m: number): this { return new Money(..) as
 * this; }` gives another object of the class. `return ok ? this : other`
 * may, which is no borrow of this one. */
function returnsThis(method) {
  const way = [];
  const seen = new Set();
  const enter = (m) => {
    seen.add(m);
    way.push({ m, calls: givesThis.get(m) === false ? undefined : handedOnThis(m)?.values() });
  };
  if (givesThis.get(method) === undefined) enter(method);
  while (way.length > 0) {
    const { calls } = way.at(-1);
    if (calls === undefined) {
      // Each on the way hands on what the next one gives.
      for (const { m } of way) givesThis.set(m, false);
      return false;
    }
    const { value: next, done } = calls.next();
    if (done) way.pop();
    else if (!seen.has(next) && givesThis.get(next) !== true) enter(next);
  }
  for (const m of seen) givesThis.set(m, true);
  return givesThis.get(method);
}

/** Whether the type a method gives is its own class, maybe with `null` or
 * `undefined`: `move(n: number): Point { ..; return this; }` of a class that
 * implements `Point` gives a value of another Rust type. */
function givesOwnClass(method) {
  const type = returnedType(method);
  return (type.isUnion() ? type.types : [type]).every((t) => (t.flags & (ts.TypeFlags.Null | ts.TypeFlags.Undefined)) !== 0
    || t.isThisType || t.symbol === method.parent.symbol);
}

/** The getter that reading `e` (`box.items`) runs. */
function getterOf(e) {
  if (!ts.isPropertyAccessExpression(e) && !ts.isElementAccessExpression(e)) return undefined;
  const symbol = checker.getSymbolAtLocation(ts.isPropertyAccessExpression(e) ? e.name : e.argumentExpression);
  if (symbol === undefined || !(symbol.flags & ts.SymbolFlags.Accessor)) return undefined;
  return symbol.declarations?.find((d) => ts.isGetAccessor(d) && units.has(d));
}

/** The static field (its constant's declaration) that `Shop.count`, or
 * `this.count` in a static method, names. */
function staticField(e) {
  const fields = staticFields(e);
  return fields.length === 1 ? fields[0] : undefined;
}

/** The static fields that `e` may name: one of `(Shop as any).count`, all of
 * `Shop[key]` where the type of `key` does not tell (issue #252). */
function staticFields(e) {
  if (!isAccess(e)) return [];
  // In `Shop[this.key]` the symbol there is the one of `key`.
  const key = ts.isPropertyAccessExpression(e) ? e.name : keyOf(e) === undefined ? undefined : e.argumentExpression;
  const symbol = key && checker.getSymbolAtLocation(key);
  const decl = symbol?.valueDeclaration;
  if (decl && ts.isPropertyDeclaration(decl)) return constItems.has(decl) ? [decl] : [];
  return ts.isPropertyAccessExpression(e) && symbol !== undefined ? [] : fieldsOf(e.expression, e).filter((d) => constItems.has(d));
}

/** The static fields of the class `owner` that `at` may name: an access, a
 * name in an object literal or an expression that gives the key. All of them
 * without `at`. */
function fieldsOf(owner, at) {
  const type = checker.getTypeAtLocation(bare(owner));
  let members;
  if (at === undefined) members = checker.getPropertiesOfType(type).filter((p) => !ts.isPrivateIdentifier(p.valueDeclaration?.name ?? p));
  else if (ts.isPropertyAccessExpression(at)) members = [checker.getPropertyOfType(type, at.name.text)];
  else if (ts.isElementAccessExpression(at)) members = membersOf(type, at.argumentExpression);
  else if (ts.isComputedPropertyName(at)) members = membersOf(type, at.expression);
  else if (ts.isObjectLiteralElementLike(at.parent)) members = [checker.getPropertyOfType(type, at.text)];
  else members = membersOf(type, at);
  return staticFieldsAmong(members);
}

/** What declares the static fields of the program among `members`. */
const staticFieldsAmong = (members) => members.map((member) => member?.valueDeclaration)
  .filter((d) => d !== undefined && ts.isPropertyDeclaration(d) && hasModifier(d, ts.SyntaxKind.StaticKeyword) && isProjectFile(d.getSourceFile()));

/** The static fields that `call` writes, of the class it is given:
 * `Object.assign(Shop, { count: 5 })`, `Reflect.set(Shop, key, 1)`. */
function fieldsWritten(call) {
  const { name, args: [owner, ...others] } = libraryCall(call);
  if (others.length === 0) return [];
  if (["Object.defineProperty", "Reflect.defineProperty", "Reflect.deleteProperty", "Reflect.set"].includes(name)) return fieldsOf(owner, others[0]);
  if (name !== "Object.assign" && name !== "Object.defineProperties") return [];
  // An object that is not written here may have any key.
  const objects = others.map(bare);
  const isWritten = objects.every((o) => ts.isObjectLiteralExpression(o) && o.properties.every((p) => p.name !== undefined));
  return isWritten ? objects.flatMap((o) => o.properties).flatMap((p) => fieldsOf(owner, p.name)) : fieldsOf(owner);
}

/** What `node` assigns to: `x` of `x = 1`, `x += 1`, `x++` and `for (x of
 * ..)`, and each target of a pattern (`[a[i], { b: this.c }] = ..`). */
function* assignedBy(node) {
  if (ts.isBinaryExpression(node) && ASSIGNMENTS.has(node.operatorToken.kind)) yield* targetsOf(node.left, node.right);
  else if ((ts.isPrefixUnaryExpression(node) || ts.isPostfixUnaryExpression(node))
    && (node.operator === ts.SyntaxKind.PlusPlusToken || node.operator === ts.SyntaxKind.MinusMinusToken)) yield node.operand;
  else if ((ts.isForOfStatement(node) || ts.isForInStatement(node)) && !ts.isVariableDeclarationList(node.initializer)) {
    yield* targetsOf(node.initializer, node.expression);
  }
}

/** The object patterns among the targets, each with the value taken apart.
 * Not those below a spread (`[...{ length }] = xs`): TypeScript's checker
 * throws when it is asked for the property that a name in them reads. */
const patterns = new Map();

function* targetsOf(target, from) {
  const e = bare(target);
  if (ts.isArrayLiteralExpression(e)) for (const part of e.elements) yield* targetsOf(part, from);
  else if (ts.isSpreadElement(e)) yield* targetsOf(e.expression, undefined);
  // `[x = 1] = ..`
  else if (ts.isBinaryExpression(e)) yield* targetsOf(e.left, from);
  else if (ts.isObjectLiteralExpression(e)) {
    if (from !== undefined) patterns.set(e, from);
    for (const p of e.properties) {
      if (ts.isShorthandPropertyAssignment(p)) yield p.name;
      else if (ts.isPropertyAssignment(p)) yield* targetsOf(p.initializer, from);
      else if (ts.isSpreadAssignment(p)) yield* targetsOf(p.expression, from);
    }
  } else yield target;
}

/** The unit a function name stands for when it is passed as a callback
 * (`rooms.forEach(markBooked)`): a function declaration, or a `const`
 * holding an arrow or function expression, also through an import. */
function callbackUnit(e) {
  if (!ts.isIdentifier(e)) return undefined;
  const decl = withBody(declarationOf(targetSymbol(checker.getSymbolAtLocation(e))));
  if (decl === undefined) return undefined;
  // A class is a unit too (its field initializers, issue #31) but no
  // callback: passed as a value (`KINDS.push(Circle)`) it has no
  // parameters to bind (issue #35).
  const fn = ts.isVariableDeclaration(decl) ? decl.initializer : decl;
  return fn !== undefined && units.has(fn) && ts.isFunctionLike(fn) ? fn : undefined;
}

/** Whether the name `id` of a function is a value there that something else
 * runs: passed on (`xs.map(pick)`), kept or given back. What it throws
 * counts there, as for an arrow function written in its place (issue #288).
 * Not where it is called, which counts as a call, compared or only read. */
function isHandedOn(id) {
  let e = ts.isPropertyAccessExpression(id.parent) && id.parent.name === id ? id.parent : id;
  while (e.parent !== bare(e.parent)) e = e.parent;
  const { parent } = e;
  if (ts.isShorthandPropertyAssignment(parent)) return true;
  if (parent.name === e || ts.isTypeOfExpression(parent) || ts.isTypeQueryNode(parent)) return false;
  // `pick.call(this, x)` runs it and `pick.bind(this)` gives it. What
  // `this.read = this.read.bind(this)` keeps is called as `read` still.
  if (ts.isPropertyAccessExpression(parent)) {
    const to = parent.parent.parent;
    const isKept = parent.name.text === "bind" && ts.isBinaryExpression(to) && ts.isPropertyAccessExpression(to.left)
      && checker.getSymbolAtLocation(to.left.name) === checker.getSymbolAtLocation(id);
    return !isKept && ["call", "apply", "bind"].includes(parent.name.text);
  }
  if (ts.isCallExpression(parent) || ts.isNewExpression(parent)) return parent.expression !== e;
  if (!ts.isBinaryExpression(parent)) return true;
  // Not the name that is set.
  const isSet = parent.left === e && parent.operatorToken.kind >= ts.SyntaxKind.FirstAssignment;
  return !isSet && EITHER_SIDE.has(parent.operatorToken.kind);
}

/** The accessors that reading or setting `e` (`box.items`, `box[key]`) may
 * run. */
function accessorsAt(e) {
  if (ts.isPropertyAccessExpression(e)) return [checker.getSymbolAtLocation(e.name)].filter(isAccessor);
  return ts.isElementAccessExpression(e) ? accessorsOf(checker.getTypeAtLocation(e.expression), e.argumentExpression) : [];
}

const isAccessor = (symbol) => symbol !== undefined && (symbol.flags & ts.SymbolFlags.Accessor) !== 0;

/** The accessors of `type` whose name `key`, an expression, may be: all of
 * them where its type does not tell. */
const accessorsOf = (type, key) => membersOf(type, key).filter(isAccessor);

/** Likewise its members of any kind. */
function membersOf(type, key) {
  const given = checker.getTypeAtLocation(key);
  const keys = checker.getBaseConstraintOfType(given) ?? given;
  if (keys.flags & ts.TypeFlags.NumberLike) return [];
  const names = keys.isUnion() ? keys.types : [keys];
  const of = checker.getApparentType(type);
  return (names.every((t) => t.isStringLiteral()) ? names.map((t) => checker.getPropertyOfType(of, t.value))
    : checker.getPropertiesOfType(of));
}

/** The accessors that taking `el` out of an object may read (`const { size }
 * = box`). */
const boundAccessors = (el) => boundMembers(el).filter(isAccessor);

/** The members that `el` of a pattern may take its value from. */
function boundMembers(el) {
  if (!ts.isObjectBindingPattern(el.parent) || el.dotDotDotToken) return [];
  const key = el.propertyName ?? el.name;
  const type = checker.getTypeAtLocation(el.parent);
  if (ts.isComputedPropertyName(key)) return membersOf(type, key.expression);
  return ts.isIdentifier(key) || ts.isStringLiteralLike(key) ? [checker.getPropertyOfType(type, key.text)] : [];
}

/** The static fields among them: `items` of `const { items } = Shop`. */
const boundFields = (el) => staticFieldsAmong(boundMembers(el));

/** What a unit does directly: throws not caught inside, calls, and
 * changes to `this`, to its parameters and to module constants.
 *
 * A change is seen through the name the unit changes it by, and through
 * local names that refer into it: a `for ... of` variable, a variable
 * (`const`, `let`, assignment) set from an expression that starts at it
 * (`rooms.find(...)`, `rooms[0]`, `Object.values(rooms)`, `a ?? rooms[0]`),
 * and the parameters of a callback an array method calls with its
 * elements (`rooms.forEach((r) => ...)`, `rooms.filter(...).find(...)`).
 * A new array of the elements (`rooms.filter(...)`, `[...rooms]`) is
 * followed too, but only a change to one of its elements changes `rooms`.
 * Names are compared by symbol, so an import alias is the constant it
 * imports and a local that shadows a constant is not that constant.
 * `body` is one node or a list (a module's top-level code). `unit` is the
 * function whose `return` statements say what it gives. */
function scanUnit(body, params, unit) {
  const facts = {
    throws: false, callees: new Set(), thisMutated: false, thisCallees: new Set(), mutated: new Set(),
    paramCallees: new Map(), constsMutated: new Set(), constCallees: new Map(), argUses: [],
    // Those of `constsMutated` changed in a member or an element.
    constsInside: new Set(),
    calls: new Set(), localTime: [],
    // For what depends on when it runs (issue #155): something read or
    // changed outside the program, the module variables it names, and
    // whether it runs a function it does not name (`runsGiven`).
    effects: false, reads: new Set(), given: false,
    // What its `return` statements give, as `value` has it.
    gives: [],
    // Where (`at`) it changes, passes or calls a method on what a function
    // gave it (`v`, as `value` has it).
    givenUses: [],
    // The project classes it names, the static methods and accessors it runs
    // on a class below their own, and the static fields it may give such a
    // class.
    classes: new Set(), subclassCalls: new Set(), staticSets: [],
    // What of it is asynchronous, as `asyncUse` has it.
    asyncUses: [],
    // The `throw` statements of a value that is no error.
    throwsOther: [],
  };
  const paramSymbols = new Map(params.map((p) => [checker.getSymbolAtLocation(p.name), p.name.text]));
  // Local names and what they hold (as `value` gives it).
  const aliases = new Map();
  // Where a parameter or a local name got a new value (`o = { ...DEFAULTS,
  // ...o };`), by its symbol, and what that has of the one before (`v`).
  const renewed = new Map();
  // Assignment targets, and whether they are read too (`x += 1`).
  const targets = new Map();
  // Where it takes something out of a field or a constant (`place`), and the
  // names of what it puts in one.
  const takenOut = [];
  const putIn = new Set();
  // Not the name of a field.
  const placeOfParam = (name) => `(${name})`;
  const place = (e) => {
    e = bare(e);
    if (ts.isIdentifier(e)) {
      const symbol = checker.getSymbolAtLocation(e);
      return paramSymbols.has(symbol) ? placeOfParam(paramSymbols.get(symbol)) : constant(symbol)?.who;
    }
    if (!ts.isPropertyAccessExpression(e)) return undefined;
    return staticField(e) ?? (bare(e.expression).kind === ts.SyntaxKind.ThisKeyword ? e.name.text : undefined);
  };
  // `this.lines = []` takes out all; `this.rows[0] = last` and
  // `this.byId.delete(id)` what is read by `keys`, or names it there.
  const takesOut = (e, keys) => {
    e = bare(e);
    if (place(e) === undefined && (ts.isElementAccessExpression(e) || ts.isPropertyAccessExpression(e))) {
      [e, keys] = [bare(e.expression), [e.argumentExpression ?? e.name]];
    }
    const from = place(e);
    if (from !== undefined) takenOut.push({ from, node: e, keys });
  };
  // What `call`, of a method that removes elements, takes out of its array,
  // map or set.
  const removedBy = (call) => {
    switch (call.expression.name.text) {
      case "clear": return [];
      case "shift": return ["0"];
      case "pop": return ["last"];
      default: return call.arguments.slice(0, 1);
    }
  };
  const putsIn = (parts) => {
    for (const part of parts) if (ts.isIdentifier(bare(part))) putIn.add(checker.getSymbolAtLocation(bare(part)));
  };
  // `const all = this.lines; this.lines = []; return all;`: `v`, named by
  // `e`, is no longer a part of what it was read from. Not where that is
  // unsure: the hint says "as long as the value is in there".
  const isTakenOut = (e, v) => {
    const symbol = ts.isIdentifier(e) ? checker.getSymbolAtLocation(e) : undefined;
    if (symbol !== undefined && putIn.has(symbol)) return false;
    return takenOut.some(({ from, node, keys }) => {
      if (node.pos <= v.read || from !== placeOf(v) || !goesOnTo(node, e)) return false;
      const names = (key) => symbol !== undefined && mentions(key, symbol);
      if (keys === undefined) {
        // `this.rows = this.rows.filter((r) => r !== found)`
        const now = ts.isBinaryExpression(node.parent) ? node.parent.right : undefined;
        return now === undefined || !readsPlace(now, from) || names(now);
      }
      if (v.key === undefined) return false;
      return keys.length === 0 || keys.some((key) => (typeof key === "string" ? key === placeOfKey(v.key) : sameText(key, v.key) || names(key)));
    });
  };
  const placeOf = ({ who, field }) => (who === "this" ? field : typeof who === "string" ? placeOfParam(who) : who);
  const readsPlace = (node, from) => place(node) === from || ts.forEachChild(node, (child) => readsPlace(child, from) || undefined) === true;
  const constant = (symbol) => {
    const target = targetSymbol(symbol);
    const decl = target?.valueDeclaration ?? target?.declarations?.[0];
    return constItems.has(decl) ? { who: decl, copy: false } : undefined;
  };
  // What an expression's value is part of: `{ who, copy, inner }`, `who`
  // being "this", a parameter's name or a module constant's declaration,
  // `copy` marking a new array (or iterator) of the elements of `who`, and
  // `inner` what may be a member or an element of `who`, not `who` itself.
  // `from` is the function, method or getter that gave the value
  // (`getStore().rows`, where nothing else is known `who` too), `deep` marks
  // a member or an element of what it gave, and `free` what `who` lost or
  // never had (`queue.shift()`). `unsure`: a method of which the project has
  // only the type (`driver.open()`) gave it, maybe anew; `loose`: `from` was
  // called on such a value. `shared`: an object by its interface, or a part
  // of one; in Rust too that is the object itself, not a copy (issue #157).
  // `before`: the given value `from` was called on (`theBank().get(id)`);
  // `args`: what it was called with; `read`: where `who` is read, and of
  // "this" the `field`; `key`: what the element of it was read by.
  // `made`: a new object that has members of `who`; what is done to it may
  // be done to them. `fresh`: a new array of such ones.
  // `undefined` for anything else.
  const either = (a, b) => (a?.inner || !b?.inner ? a ?? b : { ...(a ?? b), inner: true });
  const byType = (v, type) => (v && byInterface.isObject(type) ? { ...v, shared: true } : v);
  const value = (e) => {
    const type = checker.getTypeAtLocation(e);
    return unchangeable(type) ? undefined : byType(partOf(e), type);
  };
  const partOf = (e) => {
    if (bare(e) !== e) return value(bare(e));
    if (ts.isConditionalExpression(e)) return either(value(e.whenTrue), value(e.whenFalse));
    if (ts.isBinaryExpression(e) && EITHER_SIDE.has(e.operatorToken.kind)) return either(value(e.left), value(e.right));
    if (e.kind === ts.SyntaxKind.ThisKeyword) return { who: "this", copy: false, read: e.pos };
    if (ts.isIdentifier(e)) {
      const symbol = namedSymbol(e);
      if (symbol === undefined) return undefined;
      const last = (renewed.get(symbol) ?? []).filter(({ node }) => node.end <= e.pos && holds(node.parent, e)).at(-1);
      if (last !== undefined) return last.v;
      if (aliases.has(symbol)) return aliases.get(symbol);
      // `while (node) { if (node.key === key) return node; node = node.next; }`
      if (paramSymbols.has(symbol)) return { who: paramSymbols.get(symbol), copy: false, inner: assignedIn(e.getSourceFile()).has(symbol), read: e.pos };
      const read = constant(symbol);
      return read && { ...read, read: e.pos };
    }
    if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
      const field = staticField(e);
      if (field !== undefined) return { who: field, copy: false, read: e.pos };
      // `data.rooms` on a namespace import `data` is the constant `rooms`.
      if (ts.isPropertyAccessExpression(e) && ts.isIdentifier(e.expression)) {
        const ns = targetSymbol(checker.getSymbolAtLocation(e.expression));
        if (ns !== undefined && (ns.flags & ts.SymbolFlags.ValueModule) !== 0) {
          const symbol = checker.getSymbolAtLocation(e.name);
          return symbol === undefined ? undefined : constant(symbol);
        }
      }
      // A member or an element is part of the same value, also of a copy.
      const of = value(e.expression);
      const whole = element(of, e.argumentExpression ?? e.name);
      if (whole?.who === "this" && whole.field === undefined && whole.from === undefined) whole.field = place(e);
      const getter = getterOf(e);
      return getter === undefined ? whole : given(whole, getter);
    }
    if (ts.isArrayLiteralExpression(e) && e.elements.length === 1 && ts.isSpreadElement(e.elements[0])) {
      const whole = value(e.elements[0].expression);
      return whole && { ...whole, copy: true };
    }
    if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) {
      const callee = e.expression;
      if (handlesRejection(e)) return value(callee.expression);
      if (ts.isIdentifier(callee.expression) && e.arguments.length > 0
        && ((callee.expression.text === "Object" && ["values", "entries"].includes(callee.name.text))
          || (callee.expression.text === "Array" && callee.name.text === "from"))) {
        const whole = e.arguments.length > 1 ? mapped(value(e.arguments[0]), e) : value(e.arguments[0]);
        return whole && { ...whole, copy: true };
      }
      // Other methods (`find`, `get`, `at`, a project method) may give a
      // part of their receiver.
      const own = resolvedDeclaration(e);
      const maps = own === undefined && MAPPING_METHODS.has(callee.name.text);
      const whole = maps ? mapped(value(callee.expression), e) : value(callee.expression);
      // `[...rows].sort()` gives the new array itself.
      const copies = COPYING_METHODS.has(callee.name.text) || (own === undefined && whole?.copy === true && SAME_METHODS.has(callee.name.text));
      const taken = whole?.fresh === true && !copies;
      const part = whole && { ...whole, copy: copies || taken, fresh: whole.fresh && copies, made: taken, inner: true, key: keyIn(whole, e.arguments[0] ?? e) };
      if (own !== undefined) return units.get(own).method?.returns_this ? part : given(part, own, e);
      return part && {
        ...part, deep: whole.deep || !(copies || SAME_METHODS.has(callee.name.text)), free: whole.free || !givesPart(e),
        // What `reduce` gives may be what it began with: of another type than
        // the elements, or of an `any[]`.
        unsure: whole.unsure || !isCollectionMethod(callee.name) || (ACCUMULATING_METHODS.has(callee.name.text)
          && ((checker.getTypeAtLocation(e).flags & ts.TypeFlags.Any) !== 0 || !accumulatesElement(e))),
      };
    }
    if (ts.isCallExpression(e)) {
      const own = resolvedDeclaration(e);
      return own && given(undefined, own, e);
    }
    return undefined;
  };
  // What is in the new object or array `e` that is a part of something, and
  // whether that is all there is.
  const within = (e) => {
    const found = { parts: [], known: true };
    for (const of of madeOf(e)) {
      if (unchangeable(checker.getTypeAtLocation(of))) continue;
      const v = value(of);
      const more = v !== undefined ? { parts: [v], known: true } : isNew(of) ? within(of) : { parts: [], known: false };
      found.parts.push(...more.parts);
      found.known &&= more.known;
    }
    return found;
  };
  const element = (v, key) => v && { ...v, copy: v.fresh === true, fresh: false, made: v.fresh === true, inner: true, deep: true, key: keyIn(v, key) };
  // The array `v` that a function gave (`from`), after `map`, `flatMap` or
  // `Array.from` made another one of it: of the same elements, or of new ones
  // that are not what the function gave.
  const mapped = (v, call) => {
    if (v?.from === undefined) return v;
    const made = madeBy(call);
    if (made === "part") return v;
    if (made === "new") return { ...v, fresh: true };
    return v.who === v.from ? undefined : { ...v, from: undefined, before: undefined, args: undefined };
  };
  // What reads the element of the field or constant that `v` is in, `key`
  // when `v` is the field itself.
  const keyIn = (v, key) => (v.who === "this" && v.field === undefined ? undefined : v.key ?? key);
  // Not of who gave the object by its interface that `from` is a method of:
  // it is the same object for whoever has it.
  const given = (v, from, call) => ({
    copy: false, ...v, who: v === undefined || (v.shared && units.has(v.who)) ? from : v.who, from, deep: false, free: false, unsure: false, shared: false, fresh: false, made: false, loose: v?.unsure || v?.loose,
    before: v?.from !== undefined && !v.unsure && !v.shared ? v : undefined, args: call && argumentsOf(call),
  });
  // What the arguments of `call` are part of, up to one that is spread out.
  const argumentsOf = (call) => {
    const spread = call.arguments.findIndex(ts.isSpreadElement);
    return call.arguments.slice(0, spread < 0 ? undefined : spread).map((node) => ({ node, v: value(node) }));
  };
  const bind = (name, v) => {
    if (ts.isIdentifier(name)) {
      if (v === undefined) return;
      const symbol = checker.getSymbolAtLocation(name);
      // `let p = head; while (p) { p.n = 1; p = p.next; }`
      const moves = assignedIn(name.getSourceFile()).has(symbol);
      renewed.delete(symbol);
      if (symbol !== undefined) aliases.set(symbol, moves ? { ...v, inner: true } : v);
    } else if (ts.isObjectBindingPattern(name) || ts.isArrayBindingPattern(name)) {
      for (const part of name.elements) {
        if (ts.isOmittedExpression(part)) continue;
        const getter = boundAccessors(part).flatMap((s) => s.declarations ?? []).find((d) => ts.isGetAccessor(d) && units.has(d));
        const [field, other] = boundFields(part).filter((d) => constItems.has(d));
        if (field !== undefined && other === undefined) bind(part.name, { who: field, copy: false, read: part.pos });
        else bind(part.name, getter === undefined ? element(v, part) : given(element(v, part), getter));
      }
    }
  };
  // `function mark({ todos }: Store)`: members of the parameter.
  unit?.parameters.forEach((p, i) => ts.isIdentifier(p.name) || bind(p.name, { who: `arg${i}`, copy: false }));
  // The node being read, for where a use of a given value is.
  let at;
  const usesGiven = (v, how) => {
    if (v.from !== undefined && !v.unsure && !v.shared) facts.givenUses.push({ v, at, ...how });
  };
  // `v` is changed in place (not when it is a new array of elements).
  const changed = (v) => {
    if (v === undefined || v.copy) return;
    usesGiven(v, {});
    tellChange(facts, v);
  };
  // The value of `e` is changed in place, also when `e` is one of several
  // static fields (`Shop[key].push(1)`).
  const changedIn = (e) => {
    const fields = staticFields(bare(e));
    if (fields.length < 2) return changed(value(e));
    for (const field of fields) if (!unchangeable(checker.getTypeAtLocation(field.name))) changed({ who: field, copy: false });
  };
  // `node` gives the static `fields` of the class `owner` another value.
  const setFields = (node, owner, fields) => {
    const on = bare(owner);
    const named = ts.isIdentifier(on) ? declarationOf(namedSymbol(on)) : undefined;
    for (const field of fields) facts.constsMutated.add(field);
    // `NotFound.count = 1` gives the class that extends the field's one of
    // its own; `this` in a static method may be such a class. Once for the
    // statement: `(NotFound as any)[key] = 1` may set any of the fields.
    if (fields.some((field) => extendedClasses.has(field.parent) && named !== field.parent)) {
      facts.staticSets.push({ node, below: named !== undefined && ts.isClassDeclaration(named) });
    }
  };
  // An assignment target, `++`/`--` operand or `delete` operand changes
  // the object it is a member or element of.
  const changedAt = (target) => {
    const e = bare(target);
    if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
      const fields = staticFields(e);
      if (fields.length > 0) setFields(e, e.expression, fields);
      else changedIn(e.expression);
    }
    // `process.exitCode = 1`
    const root = rootName(e);
    if (root !== undefined && !isOwn(declarationOf(namedSymbol(root)))) facts.effects = true;
  };
  // `decl`, called on `v`, can change what `v` is part of.
  const calledOn = (v, decl) => {
    // Not a part of anything the unit changes.
    if (v === undefined || (v.copy && !v.made)) return;
    if (!v.made) usesGiven(v, { callee: decl });
    tellCall(facts, v, decl);
  };
  // Reading `box.size` or assigning to it runs the getter or the setter
  // (issue #156), as a call does; `const { size } = box` runs the getter.
  // `decl`, of `on`, may be static and run with `this` a class below its own.
  const mayRunBelow = (on, decl) => {
    if (!hasModifier(decl, ts.SyntaxKind.StaticKeyword)) return;
    const cls = on.kind === ts.SyntaxKind.ThisKeyword ? ts.findAncestor(on, ts.isClassLike)
      : ts.isIdentifier(on) ? declarationOf(namedSymbol(on)) : undefined;
    if (on.kind === ts.SyntaxKind.SuperKeyword || (cls !== undefined && ts.isClassLike(cls) && cls !== decl.parent)) facts.subclassCalls.add(decl);
  };
  const runsAccessor = (symbol, kind, caught, on, through) => {
    for (const decl of symbol?.declarations ?? []) {
      if (decl.kind !== kind || !units.has(decl)) continue;
      if (through !== undefined) mayRunBelow(bare(through), decl);
      facts.calls.add(decl);
      if (!caught) facts.callees.add(decl);
      calledOn(on, decl);
    }
  };
  // What the value a pattern takes apart is part of.
  const takenApart = (pattern) => {
    let of = pattern.parent;
    while (ts.isBindingElement(of)) of = of.parent.parent;
    if (ts.isParameter(of)) {
      return of.parent === unit ? { who: `arg${unit.parameters.indexOf(of)}`, copy: false } : elementsGiven.get(of);
    }
    if (of.initializer) return value(of.initializer);
    const loop = of.parent.parent;
    return ts.isForOfStatement(loop) ? element(value(loop.expression), loop) : undefined;
  };
  // The parameters of callbacks, and what they are given.
  const elementsGiven = new Map();
  const visit = (node, caught) => {
    at = node;
    for (const symbol of accessorsAt(node)) {
      if (targets.has(node)) runsAccessor(symbol, ts.SyntaxKind.SetAccessor, caught, value(node.expression), node.expression);
      if (targets.get(node) ?? true) runsAccessor(symbol, ts.SyntaxKind.GetAccessor, caught, value(node.expression), node.expression);
    }
    if (ts.isBindingElement(node)) {
      for (const field of boundFields(node)) if (constItems.has(field)) facts.reads.add(field);
      const from = ts.isVariableDeclaration(node.parent.parent) ? node.parent.parent.initializer : undefined;
      for (const symbol of boundAccessors(node)) runsAccessor(symbol, ts.SyntaxKind.GetAccessor, caught, takenApart(node.parent), from);
    }
    // `({ hour } = clock)`
    if (patterns.has(node.parent) && node.name !== undefined && ts.isIdentifier(node.name)) {
      const symbol = checker.getPropertySymbolOfDestructuringAssignment(node.name);
      const from = patterns.get(node.parent);
      runsAccessor(symbol, ts.SyntaxKind.GetAccessor, caught, value(from), from);
    }
    // Every unit this code can run: called (also inside `try`) or passed
    // as a value (`items.map(format)`), for what the entry point reaches.
    // A name in a type (`e: Event`) runs nothing (issue #35).
    if (ts.isIdentifier(node) && !ts.isPartOfTypeNode(node)) {
      if (readsDeclaredOnly(node)) facts.localTime.push({ node, name: node.text, declared: true });
      let d = withBody(namedSymbol(node)?.valueDeclaration);
      if (d && ts.isAccessor(d)) d = undefined;
      // `items` in `const { items } = Shop` is a name it makes.
      const isMade = ts.isBindingElement(node.parent) && node.parent.name === node;
      if (constItems.has(d) && !isMade) facts.reads.add(d);
      if (d && ts.isClassDeclaration(d)) facts.classes.add(d);
      if (d && ts.isVariableDeclaration(d)) d = d.initializer;
      if (d && units.has(d)) {
        facts.calls.add(d);
        if (!caught && ts.isFunctionLike(d) && isHandedOn(node)) facts.callees.add(d);
      }
    }
    const local = localTimeUse(node);
    if (local !== undefined) facts.localTime.push({ node, name: local });
    // Where no name says it: `Shop["count"]`, `(Shop as any).count`.
    for (const field of staticFields(node)) facts.reads.add(field);
    if (ts.isAwaitExpression(node)) facts.effects = true;
    if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
      const decl = resolvedDeclaration(node);
      if (decl !== undefined) facts.calls.add(decl);
      else {
        if (!onlyGivesValue(node)) facts.effects = true;
        if (runsGiven(node)) facts.given = true;
      }
      if (localTimeUse(node) === undefined) {
        const locale = localeUse(node);
        if (locale !== undefined) facts.localTime.push({ node, ...locale, locale: true });
      }
    }
    // Names that refer into something, before the code that uses them.
    if (ts.isForOfStatement(node) && ts.isVariableDeclarationList(node.initializer)) {
      for (const d of node.initializer.declarations) bind(d.name, element(value(node.expression), node));
    }
    if (ts.isVariableDeclaration(node) && node.initializer) {
      bind(node.name, value(node.initializer));
    }
    if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken && ts.isIdentifier(node.left)) {
      const symbol = checker.getSymbolAtLocation(node.left);
      const old = value(node.left);
      const has = isNew(node.right) ? within(node.right) : undefined;
      const now = value(node.right);
      const before = renewed.get(symbol) ?? [];
      bind(node.left, now);
      // What follows in the block has the new value, whatever ran before, and
      // that has the members of what it is made of (`rows = [...h.rows];`).
      if (has && (old || before.length > 0) && constant(symbol) === undefined && ts.isExpressionStatement(node.parent) && ts.isBlock(node.parent.parent)) {
        const [first, ...rest] = has.parts;
        const mine = old && has.parts.find((v) => v.who === old.who);
        const one = mine ?? (has.known && rest.every((v) => v.who === first.who && v.from === first.from) ? first : undefined);
        if (one !== undefined || (has.known && first === undefined)) {
          renewed.set(symbol, [...before, { node: node.parent, v: one && { ...one, copy: true, inner: true, made: now === undefined } }]);
        } else renewed.delete(symbol);
      }
    }
    if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression) && resolvedDeclaration(node) === undefined) {
      const elements = element(value(node.expression.expression), node);
      if (elements !== undefined) {
        const accumulating = ACCUMULATING_METHODS.has(node.expression.name.text);
        for (const argument of node.arguments) {
          // A project function passed by name gets the elements as its
          // parameters, the same ones an inline callback's would be.
          const callback = callbackUnit(argument) ?? callbacks.named(argument);
          if (callback !== undefined) {
            (callback.parameters ?? callback.fn.params).forEach((p, index) => {
              if (index === 0 && accumulating) return;
              const v = byType(elements, callback.parameters ? checker.getTypeAtLocation(p) : callbacks.takes(argument, index));
              usesGiven(v, { callee: callback, index });
              for (const who of owners(v)) facts.argUses.push({ who, decl: callback, index });
            });
            continue;
          }
          if (!ts.isArrowFunction(argument) && !ts.isFunctionExpression(argument)) continue;
          argument.parameters.forEach((p, i) => {
            if (i === 0 && accumulating) return;
            bind(p.name, elements);
            elementsGiven.set(p, elements);
          });
        }
      }
    }
    if (ts.isReturnStatement(node) && node.expression && unit !== undefined && ts.findAncestor(node, ts.isFunctionLike) === unit) {
      gives(node.expression);
    }
    if (ts.isThrowStatement(node)) {
      if (!caught) facts.throws = true;
      if (!isError(node.expression)) facts.throwsOther.push(node);
    }
    markUmaskValue(node);
    const later = asyncUse(node);
    if (later !== undefined) facts.asyncUses.push({ node, name: later });
    if (ts.isTryStatement(node)) {
      visit(node.tryBlock, caught || node.catchClause !== undefined);
      if (node.catchClause) visit(node.catchClause.block, caught);
      if (node.finallyBlock) visit(node.finallyBlock, caught);
      return;
    }
    for (const target of assignedBy(node)) {
      changedAt(target);
      targets.set(bare(target), !ts.isForOfStatement(node)
        && !(ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken));
    }
    if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken) {
      takesOut(node.left);
      if (!ts.isIdentifier(node.left)) putsIn(ts.isArrayLiteralExpression(node.right) ? node.right.elements : [node.right]);
    }
    if (ts.isDeleteExpression(node)) {
      changedAt(node.expression);
      takesOut(node.expression);
    }
    if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
      const own = resolvedDeclaration(node);
      const decl = own ?? callbacks.called(node);
      if (decl !== undefined) {
        if (!caught) facts.callees.add(decl);
        if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)) {
          const on = bare(node.expression.expression);
          calledOn(value(on), decl);
          mayRunBelow(on, decl);
        }
        // Passed where the callee changes its parameter (worked out below).
        (node.arguments ?? []).forEach((argument, index) => {
          if (ts.isSpreadElement(argument)) return;
          const v = value(argument);
          if (v === undefined || (v.copy && !v.made)) return;
          if (!v.made) usesGiven(v, { callee: decl, index });
          for (const who of owners(v)) facts.argUses.push({ who, decl, index });
        });
      }
      // Of a function in a field (`cache.set(..)`) the name says what it
      // does, too: that it changes a variable of its own is in no type.
      if (own === undefined && ts.isCallExpression(node)) {
        if (!caught && isThrowingRuntimeCall(node)) facts.throws = true;
        markFileOperation(node);
        if (ts.isPropertyAccessExpression(node.expression) && MUTATING_METHODS.has(node.expression.name.text)) {
          changedIn(node.expression.expression);
          if (REMOVING_METHODS.has(node.expression.name.text)) takesOut(node.expression.expression, removedBy(node));
          else putsIn(node.arguments);
          // `process.argv.shift()`
          const root = rootName(node.expression.expression);
          if (root !== undefined && isNodeFile(declarationOf(namedSymbol(root))?.getSourceFile())) facts.effects = true;
        }
        // `Object.assign(target, ...)` changes its first argument.
        const { name, args: [changed] } = libraryCall(node);
        if (name === "Object.assign" && changed !== undefined) changedIn(changed);
        const written = fieldsWritten(node).filter((d) => constItems.has(d));
        if (written.length > 0) setFields(node, changed, written);
      }
    }
    ts.forEachChild(node, (child) => visit(child, caught));
  };
  const sidesOf = (e) => (ts.isConditionalExpression(e) ? [e.whenTrue, e.whenFalse]
    : ts.isBinaryExpression(e) && EITHER_SIDE.has(e.operatorToken.kind) ? [e.left, e.right] : undefined);
  // `name`: what the `return` has where `e` is a side of what it names.
  const gives = (e, name) => {
    e = bare(e);
    // Each side of `return options ?? DEFAULTS`.
    const sides = sidesOf(e);
    if (sides !== undefined) return sides.forEach((side) => gives(side, name));
    // Of `const larger = a.n > b.n ? a : b; return larger;` too.
    const decl = ts.isIdentifier(e) && name === undefined ? declarationOf(checker.getSymbolAtLocation(e)) : undefined;
    if (decl !== undefined && ts.isVariableDeclaration(decl) && decl.initializer && sidesOf(bare(decl.initializer)) && !reassigned(decl)
      && ts.findAncestor(decl, ts.isFunctionLike) === unit) return gives(decl.initializer, e);
    const v = value(e);
    if (v !== undefined && !v.free) facts.gives.push(isTakenOut(name ?? e, v) ? { ...v, unsure: true } : v);
  };
  for (const node of [].concat(body ?? [])) visit(node, false);
  if (unit !== undefined && ts.isArrowFunction(unit) && !ts.isBlock(unit.body)) gives(unit.body);
  return facts;
}

/** Whether what follows `node` may be `end`: not where the block `node` is in
 * leaves before it (`if (old) { this.byId.delete(id); return undefined; }`),
 * nor from another function. */
function goesOnTo(node, end) {
  if (ts.findAncestor(node, ts.isFunctionLike) !== ts.findAncestor(end, ts.isFunctionLike)) return false;
  for (let at = node.parent; at !== undefined && !ts.isFunctionLike(at); at = at.parent) {
    if (holds(at, end)) return !(ts.isIfStatement(at) && holds(at.thenStatement, node) && at.elseStatement && holds(at.elseStatement, end));
    const last = ts.isBlock(at) || ts.isCaseOrDefaultClause(at) ? at.statements.at(-1) : undefined;
    if (last !== undefined && (ts.isReturnStatement(last) || ts.isThrowStatement(last))) return false;
  }
  return true;
}

const holds = (whole, part) => whole.pos <= part.pos && part.end <= whole.end;

/** What the array or object literal, or the arguments of the `new`, `e` is
 * made of: of `...rows`, `rows`. */
function madeOf(e) {
  e = bare(e);
  const members = ts.isArrayLiteralExpression(e) ? e.elements : ts.isObjectLiteralExpression(e) ? e.properties : ts.isNewExpression(e) ? e.arguments ?? [] : [];
  return members.map((member) => {
    if (ts.isPropertyAssignment(member)) return member.initializer;
    if (ts.isSpreadElement(member) || ts.isSpreadAssignment(member)) return member.expression;
    return ts.isShorthandPropertyAssignment(member) ? member.name : member;
  });
}

/** Whether `e` makes a new object or array of its own. */
function isNew(e) {
  e = bare(e);
  return ts.isObjectLiteralExpression(e) || ts.isArrayLiteralExpression(e) || ts.isNewExpression(e)
    || (ts.isCallExpression(e) && ts.isIdentifier(e.expression) && e.expression.text === "structuredClone");
}

/** Whether `node` names `symbol`. */
function mentions(node, symbol) {
  if (ts.isIdentifier(node) && checker.getSymbolAtLocation(node) === symbol) return true;
  return ts.forEachChild(node, (child) => mentions(child, symbol) || undefined) === true;
}

const sameText = (a, b) => a.getText().replace(/\s/g, "") === b.getText().replace(/\s/g, "");

/** `"0"` for the key of an array's first element, `"last"` for its last. */
function placeOfKey(key) {
  const text = key.getText().replace(/\s/g, "");
  return text === "-1" || text.endsWith(".length-1") ? "last" : text;
}

/** Whom a change of `v`, a value as `scanUnit` has it, is told of: a
 * function only where it gives a copy. */
const owners = (v) => new Set([v.who, v.from].filter((who) => who !== undefined && !(v.shared && units.has(who))));

/** Notes in `facts` that the unit changes `v` in place. */
function tellChange(facts, v) {
  for (const who of owners(v)) {
    if (who === "this") facts.thisMutated = true;
    else if (typeof who === "string") facts.mutated.add(who);
    else {
      facts.constsMutated.add(who);
      if (who === v.from ? v.deep : v.inner) facts.constsInside.add(who);
    }
  }
}

/** Notes in `facts` that the unit calls the method `decl` on `v`. */
function tellCall(facts, v, decl) {
  for (const who of owners(v)) {
    if (who === "this") facts.thisCallees.add(decl);
    else {
      const callees = typeof who === "string" ? facts.paramCallees : facts.constCallees;
      if (!callees.has(who)) callees.set(who, new Set());
      callees.get(who).add(decl);
    }
  }
}

/** Whether the method `name` is one of an array, a `Map`, a `Set` or an
 * iterator, which give what they hold. */
function isCollectionMethod(name) {
  const decl = checker.getSymbolAtLocation(name)?.valueDeclaration;
  return decl !== undefined && isLibFile(decl.getSourceFile()) && ts.isInterfaceDeclaration(decl.parent)
    && /^(Readonly|Weak)?(Array|Map|Set)$|Iterator|^Generator$/.test(decl.parent.name.text);
}

/** Whether a method of an array, a `Map` or a `Set` gives a part of its
 * receiver that stays there: not what the array lost, nor what `map` makes. */
function givesPart(call) {
  const method = call.expression.name.text;
  if (["shift", "pop", "splice", "map", "flatMap"].includes(method)) return false;
  return !ACCUMULATING_METHODS.has(method) || accumulatesElement(call);
}

/** What the callback of `map`, `flatMap` or `Array.from` makes of each
 * element: `"part"` where it gives the element or a part of it (`(t) =>
 * t.items`), `"new"` where a new object that has such a part (`(t) => ({ ...t
 * })`), `undefined` for anything else. */
function madeBy(call) {
  const flat = call.expression.name.text === "flatMap";
  const fn = call.arguments.map(bare).find((a) => ts.isArrowFunction(a) || ts.isFunctionExpression(a));
  if (fn === undefined || fn.parameters.length === 0) return undefined;
  const names = new Set();
  const collect = (name) => {
    if (ts.isIdentifier(name)) names.add(checker.getSymbolAtLocation(name));
    else for (const part of name.elements) if (!ts.isOmittedExpression(part)) collect(part.name);
  };
  collect(fn.parameters[0].name);
  // The element, or a part of it that stays in there.
  const isPart = (e) => {
    e = bare(e);
    if (unchangeable(checker.getTypeAtLocation(e))) return false;
    if (ts.isIdentifier(e)) return names.has(namedSymbol(e));
    if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) return isPart(e.expression);
    return ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression) && isCollectionMethod(e.expression.name)
      && givesPart(e) && isPart(e.expression.expression);
  };
  const hasPart = (e) => madeOf(e).some((of) => isPart(of) || hasPart(of));
  const given = returnsOf(fn).flatMap(choicesOf).flatMap((e) => (flat && ts.isArrayLiteralExpression(e) ? madeOf(e) : [e]));
  return given.some(isPart) ? "part" : given.some(hasPart) ? "new" : undefined;
}

/** What `e` may give: each side of a choice. */
function choicesOf(e) {
  e = bare(e);
  if (ts.isConditionalExpression(e)) return [e.whenTrue, e.whenFalse].flatMap(choicesOf);
  return ts.isBinaryExpression(e) && EITHER_SIDE.has(e.operatorToken.kind) ? [e.left, e.right].flatMap(choicesOf) : [e];
}

/** The expressions that the function `fn` returns. */
function returnsOf(fn) {
  if (!ts.isBlock(fn.body)) return [fn.body];
  const found = [];
  const visit = (node) => {
    if (ts.isReturnStatement(node) && node.expression) found.push(node.expression);
    else if (!ts.isFunctionLike(node)) ts.forEachChild(node, visit);
  };
  ts.forEachChild(fn.body, visit);
  return found;
}

/** `rows.reduce((a, b) => (a.n > b.n ? a : b))` gives one of the elements. */
function accumulatesElement(call) {
  const element = checker.getIndexTypeOfType(checker.getTypeAtLocation(call.expression.expression), ts.IndexKind.Number);
  return element !== undefined
    && checker.getNonNullableType(element) === checker.getNonNullableType(checker.getTypeAtLocation(call));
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
  // `const same: Same = (v) => v` has the type parameters of `Same`.
  if (!node.typeParameters && ts.isVariableDeclaration(node.parent)) {
    const [shape] = checker.getTypeAtLocation(node).getCallSignatures();
    fn.type_params = (shape?.typeParameters ?? []).map((t) => t.symbol.name);
  }
  // Scanned once every unit is known (below `modules`). Parameter default
  // values run with the body (`function stamp(now = new Date())`, issue
  // #35), and so do the getters a pattern reads.
  const body = [
    ...node.parameters.flatMap((p) => [...(p.initializer ? [p.initializer] : []), ...(ts.isIdentifier(p.name) ? [] : [p.name])]),
    ...(node.body ? [node.body] : []),
  ];
  units.set(node, { fn, facts: null, method: null, body, params: node.parameters.filter((p) => ts.isIdentifier(p.name)) });
  const modes = fileModesOf(body);
  if (modes.length > 0) fn.file_modes = modes;
  return fn;
}

// ----------------------------------------------------------- file modes

/** The runtime's calls that make a file or folder, with the place of
 * their options argument (`mkdirSync`'s may be the mode itself). */
const MODE_CALLS = new Map([["writeFileSync", 2], ["appendFileSync", 2], ["mkdirSync", 1]]);
const MAX_MODE_DEPTH = 16;

/** Every call of [`MODE_CALLS`] in `body` (one node or a list, nested
 * functions included) with where its permission bits come from (issue
 * #41): `mode` is null when the call gives none (no options argument, a
 * string as an encoding, an object whose type or value has no `mode`).
 * Otherwise the answer meets it by passing one of `names` (a name that
 * stands for the whole mode: `dirMode`, a parameter `perm`, the options
 * variable `opts`, a callee `makeOptions`), or by passing every one of
 * `literals` and `parts` (the names it also depends on: a condition, a
 * branch's name). `from` says what was followed (`literal`, `local`,
 * `constant`, `parameter`, `destructuring`, `member`, `assignment`,
 * `branch`, `expression`, `call`, `unknown`). */
function fileModesOf(body) {
  const records = [];
  // Function-like nodes around the node visited: a call in an arrow or a
  // function expression is in a function literal (issue #69).
  let inFunction = 0;
  const visit = (node) => {
    if (ts.isCallExpression(node)) {
      const fsName = fsFunctionName(node);
      const name = fsName ?? unresolvedModeCall(node);
      if (name !== undefined && MODE_CALLS.has(name)) {
        const arg = node.arguments[MODE_CALLS.get(name)];
        let mode = arg === undefined ? undefined : optionMode(arg, name === "mkdirSync", 0, new Set());
        // `writeFileSync(...args)`, `writeFileSync(p, ...rest)`: the options
        // may be in the spread (issue #47).
        if (node.arguments.slice(0, MODE_CALLS.get(name) + 1).some(ts.isSpreadElement)) mode = unknownMode();
        // A call that may not be fs's: no mode where none is proven (no
        // options, an encoding, an object without `mode`), else unknown
        // (issue #47).
        if (fsName === undefined && mode !== undefined) mode = unknownMode();
        const recorded = mode === undefined ? null : recordedMode(mode);
        if (recorded !== null && recorded.names.length + recorded.literals.length + recorded.parts.length === 0) {
          markOnce(node, `${FILE_MODE_UNKNOWN} (${name})`);
        }
        // Issue #71: the most bits the call can give, only for fs's own.
        const spread = node.arguments.slice(0, MODE_CALLS.get(name) + 1).some(ts.isSpreadElement);
        const bound = fsName === undefined || spread ? undefined
          : optionBound(arg, name === "mkdirSync", DEFAULT_MODES.get(name), 0);
        records.push({
          call: name,
          line: spanOf(node).line,
          options: arg === undefined ? null : excerptOf(arg),
          mode: recorded,
          ...(inFunction > 0 ? { in_function_literal: true } : {}),
          ...(bound !== undefined ? { bound } : {}),
        });
      }
    }
    const functionLike = ts.isFunctionLike(node);
    if (functionLike) inFunction += 1;
    ts.forEachChild(node, visit);
    if (functionLike) inFunction -= 1;
  };
  for (const node of [].concat(body ?? [])) visit(node);
  return records;
}

/** Whether the callee name `id` is a project function: it resolves to
 * function or method declarations in project files (`function f`, a class
 * method, a method of a parameter's type), or else every call signature
 * of its type is declared in a project file (a local arrow function, a
 * property typed `(p: string) => void`). A local, a destructured name or
 * a property that is `any` (`const { writeFileSync } = deps` on `deps:
 * any`, `deps: { writeFileSync: any }`) is not (issue #47). */
function projectDeclared(id) {
  const target = targetSymbol(checker.getSymbolAtLocation(id));
  const decls = target?.declarations ?? [];
  const isFunction = (d) => ts.isFunctionDeclaration(d) || ts.isMethodDeclaration(d) || ts.isMethodSignature(d);
  if (decls.length > 0 && decls.every((d) => isFunction(d) && isProjectFile(d.getSourceFile()))) return true;
  const type = checker.getTypeAtLocation(id);
  if ((type.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown)) !== 0) return false;
  const signatures = checker.getSignaturesOfType(type, ts.SignatureKind.Call);
  return signatures.length > 0
    && signatures.every((s) => s.declaration !== undefined && isProjectFile(s.declaration.getSourceFile()));
}

/** The name of a call named like a [`MODE_CALLS`] function that is not
 * `node:fs`'s and is no project function either (`deps.writeFileSync(..)`
 * on `deps: any`, see [`projectDeclared`]): it may make a file with a mode
 * no one can follow (issue #45). A project method or a member of a
 * parameter's type (`disk.writeFileSync`, `deps: { writeFileSync(..):
 * void }`) is not fs and is left out; comments, strings and type
 * annotations are no calls. A function of `fs/promises` is known by its type,
 * whatever its name (`export const { writeFile: save } = fs.promises`). */
function unresolvedModeCall(call) {
  const callee = bare(call.expression);
  if (namesPromises) {
    const [declared] = checker.getSignaturesOfType(checker.getTypeAtLocation(callee), ts.SignatureKind.Call).map((s) => s.declaration);
    if (isNodeFile(declared?.getSourceFile()) && PROMISED.has(declared.name?.text)) return promisedName(declared.name.text, true);
  }
  const id = ts.isIdentifier(callee) ? callee : ts.isPropertyAccessExpression(callee) ? callee.name : undefined;
  if (id === undefined || !MODE_CALLS.has(id.text) || projectDeclared(id)) return undefined;
  return id.text;
}

/* Every function below returns undefined only where the call is proven to
 * give no mode (no value, a string as an encoding, an object without
 * `mode`, a name bound only to such values). Where the source cannot be
 * followed it returns a mode marked `incomplete` (issue #43): when
 * recorded, its literals and parts are dropped, so only a name standing
 * for the whole meets it, and with no such name the answer check refuses
 * the call. */
const newMode = () => ({ names: new Set(), literals: new Set(), parts: new Set(), from: new Set(), incomplete: false });
const givesMode = (m) => m !== undefined && m.names.size + m.literals.size + m.parts.size > 0;

/** A mode whose source could not be followed. */
function unknownMode() {
  const m = newMode();
  m.from.add("unknown");
  m.incomplete = true;
  return m;
}

/** The IR form of `m` (`ModeSource`). */
function recordedMode(m) {
  const whole = !m.incomplete;
  return {
    names: [...m.names],
    literals: whole ? [...m.literals].sort((a, b) => a - b) : [],
    parts: whole ? [...m.parts].sort() : [],
    from: [...m.from],
  };
}

/** `m` is the same value as `into`: its names stand for `into` too.
 * Whether there was a mode to join. */
function joinSame(into, m) {
  if (m === undefined) return false;
  for (const key of ["names", "literals", "parts", "from"]) for (const x of m[key]) into[key].add(x);
  if (m.incomplete) into.incomplete = true;
  return true;
}

/** `m` is one of the values `into` is made of (a branch, an operand, a
 * later assignment): the first name standing for it is needed, or else
 * its literals and parts. Whether there was a mode to join. */
function joinPart(into, m) {
  if (m === undefined) return false;
  if (m.names.size > 0) into.parts.add([...m.names][0]);
  else {
    for (const v of m.literals) into.literals.add(v);
    for (const n of m.parts) into.parts.add(n);
    if (m.incomplete) into.incomplete = true;
  }
  for (const f of m.from) into.from.add(f);
  return true;
}

function bare(e) {
  // What waits for a promise has its value (issue #269).
  while (ts.isAwaitExpression(e = withoutParens(e))) e = e.expression;
  return e;
}
function withoutParens(e) {
  while (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isNonNullExpression(e)
    || ts.isSatisfiesExpression(e) || ts.isTypeAssertionExpression(e)) e = e.expression;
  return e;
}

/** `undefined`, `null` or `void 0`: no value. */
function isNoValue(e) {
  if (e.kind === ts.SyntaxKind.NullKeyword || ts.isVoidExpression(e)) return true;
  return ts.isIdentifier(e) && e.text === "undefined";
}

/** What a type can be, for an options argument: `none` (only undefined
 * or null), `string`, `number`, `no-mode` (objects whose declared
 * properties leave out `mode`: `{ flag: "a" }`, `{ recursive: true }`) or
 * `other` (an object with `mode`, a mix, or a type the checker does not
 * know). A type that takes any key (`Record<string, number>`,
 * `{ [k: string]: unknown }`) or declares none (`{}`) may still hold a
 * `mode`, so its value is followed (issue #43). */
function modeTypeKind(type) {
  const members = type.isUnion() ? type.types : [type];
  const values = members.filter((t) => (t.flags & (ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void)) === 0);
  if (values.length === 0) return "none";
  if (values.every((t) => (t.flags & ts.TypeFlags.StringLike) !== 0)) return "string";
  if (values.every((t) => (t.flags & ts.TypeFlags.NumberLike) !== 0)) return "number";
  const noMode = (t) => (t.flags & ts.TypeFlags.Object) !== 0 && checker.getPropertyOfType(t, "mode") === undefined
    && checker.getIndexInfosOfType(t).length === 0 && checker.getPropertiesOfType(t).length > 0;
  if (values.every(noMode)) return "no-mode";
  return "other";
}

/** Whether `e` is cast to Node's `BufferEncoding` on the way to its value
 * (`args.encoding as BufferEncoding`, `<BufferEncoding>x`, `satisfies`):
 * [`bare`] strips the cast, and with it the type the checker cannot
 * resolve (issue #43). */
function castsEncoding(e) {
  while (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isNonNullExpression(e)
    || ts.isSatisfiesExpression(e) || ts.isTypeAssertionExpression(e)) {
    if (!ts.isParenthesizedExpression(e) && !ts.isNonNullExpression(e) && namesEncoding(e.type)) return true;
    e = e.expression;
  }
  return false;
}

/** Whether a type annotation names Node's `BufferEncoding` (an encoding,
 * also through a project alias or with `| undefined`), which the checker
 * cannot resolve: the frontend loads no `@types/node`. */
function namesEncoding(typeNode, depth = 0) {
  if (typeNode === undefined || depth > 8) return false;
  if (ts.isParenthesizedTypeNode(typeNode)) return namesEncoding(typeNode.type, depth + 1);
  if (ts.isUnionTypeNode(typeNode)) {
    const noValue = (t) => t.kind === ts.SyntaxKind.UndefinedKeyword
      || (ts.isLiteralTypeNode(t) && t.literal.kind === ts.SyntaxKind.NullKeyword);
    const values = typeNode.types.filter((t) => !noValue(t));
    return values.length > 0 && values.every((t) => namesEncoding(t, depth + 1));
  }
  if (!ts.isTypeReferenceNode(typeNode)) return false;
  const name = typeNode.typeName.getText();
  if (name === "BufferEncoding" || name === "NodeJS.BufferEncoding") return true;
  const decl = checker.getSymbolAtLocation(typeNode.typeName)?.declarations?.[0];
  return decl !== undefined && ts.isTypeAliasDeclaration(decl) && namesEncoding(decl.type, depth + 1);
}

/** Whether the name or member `e` is declared as a `BufferEncoding`
 * ([`namesEncoding`]): a parameter, a variable, a property, or a name
 * destructured from an object whose property is. */
function declaredEncoding(e) {
  const at = ts.isPropertyAccessExpression(e) ? e.name : e;
  if (!ts.isIdentifier(at)) return false;
  const decl = targetSymbol(checker.getSymbolAtLocation(at))?.valueDeclaration;
  if (decl === undefined) return false;
  if (ts.isBindingElement(decl)) {
    const key = (decl.propertyName ?? decl.name).getText();
    const prop = checker.getPropertyOfType(checker.getTypeAtLocation(decl.parent), key);
    return namesEncoding(prop?.valueDeclaration?.type);
  }
  return namesEncoding(decl.type);
}

/** The project names in `e` (locals, parameters, constants and project
 * properties; `Math`, `parseInt` and other runtime names left out). */
function projectNames(e) {
  const names = [];
  const visit = (node) => {
    if (ts.isIdentifier(node) && !ts.isPartOfTypeNode(node)) {
      const symbol = targetSymbol(checker.getSymbolAtLocation(node));
      const decl = symbol?.valueDeclaration ?? symbol?.declarations?.[0];
      if (decl !== undefined && isProjectFile(decl.getSourceFile()) && !names.includes(node.text)) names.push(node.text);
    }
    ts.forEachChild(node, visit);
  };
  visit(e);
  return names;
}

/** The mode of an options argument (`{ mode }`, `opts`, `0o700` for
 * `mkdirSync`, whose `mkdir` reads a string as a mode too). */
function optionMode(e, mkdir, depth, seen) {
  if (e === undefined) return undefined;
  if (depth > MAX_MODE_DEPTH) return unknownMode();
  const castToEncoding = !mkdir && castsEncoding(e);
  e = bare(e);
  if (isNoValue(e) || castToEncoding) return undefined;
  const kind = modeTypeKind(checker.getTypeAtLocation(e));
  if (kind === "none" || kind === "no-mode" || (kind === "string" && !mkdir)) return undefined;
  if (kind === "other" && !mkdir && declaredEncoding(e)) return undefined;
  if (kind === "number" || kind === "string") return valueMode(e, depth, seen);
  const follow = mkdir ? mkdirOptionMode : writeOptionMode;
  if (ts.isObjectLiteralExpression(e)) {
    const m = newMode();
    let found = false;
    for (const p of e.properties) {
      if (ts.isPropertyAssignment(p) && !ts.isComputedPropertyName(p.name) && p.name.text === "mode") {
        found = joinSame(m, valueMode(p.initializer, depth + 1, seen)) || found;
      } else if (ts.isShorthandPropertyAssignment(p) && p.name.text === "mode") {
        found = joinSame(m, nameMode(p.name, checker.getShorthandAssignmentValueSymbol(p), depth + 1, seen, valueMode, false)) || found;
      } else if (ts.isSpreadAssignment(p)) {
        found = joinSame(m, follow(p.expression, depth + 1, seen)) || found;
      } else if (computedOrModeAccessor(p)) {
        // `{ [key]: 0o700 }`, `get mode() { .. }`: unknown (issue #45).
        found = joinSame(m, unknownMode()) || found;
      }
    }
    return found ? m : undefined;
  }
  return shapeMode(e, depth, seen, follow, true);
}

/** An object literal member whose key is computed (`[key]: 0o700`), or an
 * accessor named `mode`: either may give a mode the frontend cannot read. */
function computedOrModeAccessor(p) {
  const accessor = ts.isGetAccessorDeclaration(p) || ts.isSetAccessorDeclaration(p);
  if (!accessor && !ts.isPropertyAssignment(p)) return false;
  if (ts.isComputedPropertyName(p.name)) return true;
  return accessor && p.name.text === "mode";
}

/* [`optionMode`] for each call kind, as functions of their own: the cache
 * of [`declarationMode`] tells followers apart by identity. */
function mkdirOptionMode(e, depth, seen) {
  return optionMode(e, true, depth, seen);
}

function writeOptionMode(e, depth, seen) {
  return optionMode(e, false, depth, seen);
}

/** The mode of an expression that is the permission bits themselves
 * (`0o700`, `dirMode`, `secret ? 0o600 : 0o644`, `cfg.dirMode`). */
function valueMode(e, depth, seen) {
  if (e === undefined) return undefined;
  if (depth > MAX_MODE_DEPTH) return unknownMode();
  e = bare(e);
  if (isNoValue(e)) return undefined;
  if (ts.isNumericLiteral(e)) {
    const m = newMode();
    m.literals.add(Number(e.text));
    m.from.add("literal");
    return m;
  }
  if (ts.isStringLiteralLike(e)) {
    if (!/^[0-7]+$/.test(e.text)) return undefined;
    const m = newMode();
    m.literals.add(parseInt(e.text, 8));
    m.from.add("literal");
    return m;
  }
  if (ts.isBinaryExpression(e) && e.operatorToken.kind !== ts.SyntaxKind.QuestionQuestionToken
    && e.operatorToken.kind !== ts.SyntaxKind.BarBarToken) {
    const m = newMode();
    const left = joinPart(m, valueMode(e.left, depth + 1, seen));
    const right = joinPart(m, valueMode(e.right, depth + 1, seen));
    if (!left && !right) return undefined;
    m.from.add("expression");
    return m;
  }
  // `+process.env.DIR_MODE!`, `~0o077`: the operand, as a part.
  if (ts.isPrefixUnaryExpression(e)) {
    const m = newMode();
    if (!joinPart(m, valueMode(e.operand, depth + 1, seen))) return undefined;
    m.from.add("expression");
    return m;
  }
  return shapeMode(e, depth, seen, valueMode, false);
}

/** What `optionMode` and `valueMode` share: names, members, branches,
 * calls, and the project names of anything else. */
function shapeMode(e, depth, seen, follow, options) {
  if (ts.isIdentifier(e)) return nameMode(e, checker.getSymbolAtLocation(e), depth, seen, follow, options);
  if (ts.isConditionalExpression(e)) return branchMode([e.whenTrue, e.whenFalse], e.condition, depth, seen, follow);
  if (ts.isBinaryExpression(e) && (e.operatorToken.kind === ts.SyntaxKind.QuestionQuestionToken
    || e.operatorToken.kind === ts.SyntaxKind.BarBarToken)) {
    return branchMode([e.left, e.right], undefined, depth, seen, follow);
  }
  const m = newMode();
  if (ts.isPropertyAccessExpression(e)) {
    m.names.add(e.name.text);
    m.from.add("member");
    const symbol = checker.getSymbolAtLocation(e.name);
    const decl = symbol?.valueDeclaration;
    if (decl !== undefined && isProjectFile(decl.getSourceFile()) && !seen.has(decl) && ts.isPropertyAssignment(decl)) {
      // Cached like a name (issue #45): spreads of `p.a` at every level
      // would follow each initializer again.
      const next = new Set(seen).add(decl);
      joinSame(m, cachedMode(decl, follow, () => follow(decl.initializer, depth + 1, next)));
    }
    return m;
  }
  // A project function stands by its name (`makeOptions()`); a call
  // outside the project (`parseInt(text, 8)`, `Number(text)`) has a name
  // no answer can pass, so the project names in it are its parts, and with
  // none it is unknown (issue #45).
  if (ts.isCallExpression(e)) {
    const callee = bare(e.expression);
    const id = ts.isIdentifier(callee) ? callee : ts.isPropertyAccessExpression(callee) ? callee.name : undefined;
    if (id !== undefined && projectDeclared(id)) {
      m.names.add(id.text);
      m.from.add("call");
      return m;
    }
  }
  // The project names and environment variables in it: `parseInt(
  // process.env.DIR_MODE ?? "700", 8)` asks for `DIR_MODE` as
  // `+process.env.DIR_MODE!` does (a member's last name, issue #47).
  for (const name of [...projectNames(e), ...envNames(e)]) m.parts.add(name);
  m.from.add("expression");
  // No project name to follow (`process.argv[3]!`): unknown, not none.
  return givesMode(m) ? m : unknownMode();
}

/** The environment variables `e` reads by name: `process.env.NAME`,
 * `process.env["NAME"]` on Node's global `process`. */
function envNames(e) {
  const names = [];
  const visit = (node) => {
    const key = ts.isPropertyAccessExpression(node) ? node.name.text
      : ts.isElementAccessExpression(node) && ts.isStringLiteralLike(node.argumentExpression) ? node.argumentExpression.text
        : undefined;
    if (key !== undefined && isGlobalProcess(bare(node.expression), "env") && !names.includes(key)) names.push(key);
    ts.forEachChild(node, visit);
  };
  visit(e);
  return names;
}

/** Branches of a condition or of `??`/`||`: each one a part, with the
 * project names of the condition. No branch with a mode, no mode. */
function branchMode(branches, condition, depth, seen, follow) {
  const m = newMode();
  let found = false;
  for (const b of branches) found = joinPart(m, follow(b, depth + 1, seen)) || found;
  if (!found) return undefined;
  if (condition !== undefined) for (const name of projectNames(condition)) m.parts.add(name);
  m.from.add("branch");
  return m;
}

/** Assignments in a source file (`x = ...`, `x.mode = ...`, and compound
 * ones: `x &= ...`, `x.mode ??= ...`), cached. */
const assignmentCache = new Map();
function assignmentsIn(sf) {
  if (!assignmentCache.has(sf)) {
    const found = [];
    const visit = (node) => {
      if (ts.isBinaryExpression(node) && node.operatorToken.kind >= ts.SyntaxKind.FirstAssignment
        && node.operatorToken.kind <= ts.SyntaxKind.LastAssignment) found.push(node);
      ts.forEachChild(node, visit);
    };
    visit(sf);
    assignmentCache.set(sf, found);
  }
  return assignmentCache.get(sf);
}

/** A name: it stands for its mode, and gives what its declaration gives
 * ([`declarationMode`]); none only when every value it is bound to is
 * proven to give none. */
function nameMode(id, symbol, depth, seen, follow, options) {
  const target = targetSymbol(symbol);
  const decl = target?.valueDeclaration ?? target?.declarations?.[0];
  const m = newMode();
  m.names.add(id.text);
  if (decl === undefined || !isProjectFile(decl.getSourceFile())) {
    m.from.add("unknown");
    return m;
  }
  if (seen.has(decl)) return m;
  const given = declarationMode(decl, target, depth, new Set(seen).add(decl), follow, options);
  if (given === null) return undefined;
  joinSame(m, given);
  return m;
}

/** What a project declaration gives, followed once per declaration and
 * follower (issue #43: alias chains that assign each name twice made the
 * walk exponential): null when proven to give no mode. A function's own
 * variable gives what it is bound to, and later assignments to it (and,
 * as options, to its `mode`: `opts.mode = 0o700`) as parts; a compound
 * assignment (`mode &= ~0o077`) leaves only the name. A module constant
 * does the same as options (an options object passed whole, issue #35);
 * as the bits themselves its name is needed (issue #31). A parameter, a
 * destructured name or anything else stands by its name alone. */
function declarationMode(decl, target, depth, seen, follow, options) {
  return cachedMode(decl, follow, () => followDeclaration(decl, target, depth, seen, follow, options));
}

/** What `compute` gives for `decl` and `follow`, worked out once. */
const declarationModes = new Map();
function cachedMode(decl, follow, compute) {
  let byFollower = declarationModes.get(decl);
  if (byFollower === undefined) declarationModes.set(decl, (byFollower = new Map()));
  if (!byFollower.has(follow)) byFollower.set(follow, compute());
  return byFollower.get(follow);
}

function followDeclaration(decl, target, depth, seen, follow, options) {
  const m = newMode();
  if (ts.isParameter(decl)) {
    m.from.add("parameter");
    return m;
  }
  if (ts.isBindingElement(decl)) {
    m.from.add("destructuring");
    return m;
  }
  if (!ts.isVariableDeclaration(decl)) {
    m.from.add("unknown");
    return m;
  }
  if (isModuleConst(decl)) {
    m.from.add("constant");
    if (!options) return m;
  } else {
    m.from.add("local");
  }
  let bound = decl.initializer !== undefined;
  let found = false;
  if (decl.initializer !== undefined) found = joinSame(m, follow(decl.initializer, depth + 1, seen));
  const compound = () => {
    m.incomplete = true;
    m.from.add("compound");
    found = true;
  };
  for (const a of assignmentsIn(decl.getSourceFile())) {
    const left = bare(a.left);
    const plain = a.operatorToken.kind === ts.SyntaxKind.EqualsToken;
    const same = (x) => ts.isIdentifier(x) && targetSymbol(checker.getSymbolAtLocation(x)) === target;
    if (same(left)) {
      bound = true;
      if (plain) found = joinPart(m, follow(a.right, depth + 1, seen)) || found;
      else compound();
    } else if (options && (ts.isPropertyAccessExpression(left) || ts.isElementAccessExpression(left)) && same(bare(left.expression))) {
      const key = ts.isPropertyAccessExpression(left) ? left.name.text
        : ts.isStringLiteralLike(left.argumentExpression) ? left.argumentExpression.text : undefined;
      if (key !== "mode") continue;
      bound = true;
      if (!plain) {
        compound();
        continue;
      }
      const later = valueMode(a.right, depth + 1, seen);
      if (later !== undefined) m.from.add("assignment");
      found = joinPart(m, later) || found;
    }
  }
  return bound && !found ? null : m;
}

/* Issue #71: the most permission bits a file-making call can give, for
 * the cap the rules put on the runtime's write functions: every bit any
 * value of its options can have, the call's default where a value gives
 * no mode, or undefined when a value cannot be followed to numbers. Sound
 * before precise: what is only partly known gives no bound. Followed are
 * literals, constant expressions, `|`, `^`, `&`, `??`, `||`, conditions,
 * object literals with `mode` (and spreads of such), and the plain
 * variables the module binds to such values; parameters, members, calls
 * and options objects passed by name are not (another reference may
 * change an object's `mode`). */
const DEFAULT_MODES = new Map([["writeFileSync", 0o666], ["appendFileSync", 0o666], ["mkdirSync", 0o777]]);
const MAX_BOUND_DEPTH = 32;

/** `v` as a uint32 bit set, else undefined. */
function u32(v) {
  return Number.isInteger(v) && v >= 0 && v <= 0xffffffff ? v : undefined;
}

/** The bound of an options argument (`{ mode }`, `"utf8"`, a mode for
 * `mkdirSync`), `dflt` where it gives no mode. */
function optionBound(e, mkdir, dflt, depth) {
  if (e === undefined) return dflt;
  if (depth > MAX_BOUND_DEPTH) return undefined;
  const castToEncoding = !mkdir && castsEncoding(e);
  e = bare(e);
  if (isNoValue(e) || castToEncoding) return dflt;
  const kind = modeTypeKind(checker.getTypeAtLocation(e));
  if (kind === "none" || kind === "no-mode" || (kind === "string" && !mkdir)) return dflt;
  if (kind === "other" && !mkdir && declaredEncoding(e)) return dflt;
  if (kind === "number" || kind === "string") return valueBound(e, dflt, depth + 1);
  if (ts.isObjectLiteralExpression(e)) {
    let bound = 0;
    let explicit = false;
    for (const p of e.properties) {
      let b = 0;
      if (ts.isPropertyAssignment(p) && !ts.isComputedPropertyName(p.name) && p.name.text === "mode") {
        b = valueBound(p.initializer, dflt, depth + 1);
        explicit = true;
      } else if (ts.isShorthandPropertyAssignment(p) && p.name.text === "mode") {
        b = nameBound(checker.getShorthandAssignmentValueSymbol(p), dflt, depth + 1);
        explicit = true;
      } else if (ts.isSpreadAssignment(p)) {
        b = optionBound(p.expression, mkdir, dflt, depth + 1);
      } else if (computedOrModeAccessor(p)) {
        b = undefined;
      }
      if (b === undefined) return undefined;
      bound = (bound | b) >>> 0;
    }
    return explicit ? bound : (bound | dflt) >>> 0;
  }
  if (ts.isConditionalExpression(e)) return joinBounds([e.whenTrue, e.whenFalse], (x) => optionBound(x, mkdir, dflt, depth + 1));
  if (ts.isBinaryExpression(e) && (e.operatorToken.kind === ts.SyntaxKind.QuestionQuestionToken
    || e.operatorToken.kind === ts.SyntaxKind.BarBarToken)) {
    return joinBounds([e.left, e.right], (x) => optionBound(x, mkdir, dflt, depth + 1));
  }
  return undefined;
}

/** Every value's bound together, undefined when one has none. */
function joinBounds(values, of) {
  let bound = 0;
  for (const v of values) {
    const b = of(v);
    if (b === undefined) return undefined;
    bound = (bound | b) >>> 0;
  }
  return bound;
}

/** The bound of the permission bits themselves (`0o600`, `dirMode`,
 * `secret ? 0o600 : 0o644`, `base | 0o100`); `dflt` for no value. */
function valueBound(e, dflt, depth) {
  if (e === undefined) return dflt;
  if (depth > MAX_BOUND_DEPTH) return undefined;
  e = bare(e);
  if (isNoValue(e)) return dflt;
  const exact = constValue(e, depth);
  if (exact !== undefined) return u32(exact);
  if (ts.isStringLiteralLike(e)) return /^[0-7]+$/.test(e.text) ? u32(parseInt(e.text, 8)) : undefined;
  if (ts.isIdentifier(e)) return nameBound(checker.getSymbolAtLocation(e), dflt, depth + 1);
  if (ts.isConditionalExpression(e)) return joinBounds([e.whenTrue, e.whenFalse], (x) => valueBound(x, dflt, depth + 1));
  if (ts.isBinaryExpression(e)) {
    const op = e.operatorToken.kind;
    const left = () => valueBound(e.left, dflt, depth + 1);
    const right = () => valueBound(e.right, dflt, depth + 1);
    if (op === ts.SyntaxKind.QuestionQuestionToken || op === ts.SyntaxKind.BarBarToken
      || op === ts.SyntaxKind.BarToken || op === ts.SyntaxKind.CaretToken) {
      return joinBounds([e.left, e.right], (x) => valueBound(x, dflt, depth + 1));
    }
    if (op === ts.SyntaxKind.AmpersandToken) {
      // a & b has no bit either side lacks.
      const a = left();
      const b = right();
      if (a !== undefined && b !== undefined) return (a & b) >>> 0;
      return a ?? b;
    }
  }
  return undefined;
}

/** The value of a constant expression of numbers (`0o777 & ~0o022`,
 * `0o400 + 0o200`, a `const` bound to one), else undefined. */
function constValue(e, depth) {
  if (e === undefined || depth > MAX_BOUND_DEPTH) return undefined;
  e = bare(e);
  if (ts.isNumericLiteral(e)) return Number(e.text);
  if (ts.isPrefixUnaryExpression(e)) {
    const v = constValue(e.operand, depth + 1);
    if (v === undefined) return undefined;
    switch (e.operator) {
      case ts.SyntaxKind.MinusToken: return -v;
      case ts.SyntaxKind.PlusToken: return v;
      case ts.SyntaxKind.TildeToken: return ~v;
      default: return undefined;
    }
  }
  if (ts.isBinaryExpression(e)) {
    const a = constValue(e.left, depth + 1);
    const b = a === undefined ? undefined : constValue(e.right, depth + 1);
    if (b === undefined) return undefined;
    switch (e.operatorToken.kind) {
      case ts.SyntaxKind.PlusToken: return a + b;
      case ts.SyntaxKind.MinusToken: return a - b;
      case ts.SyntaxKind.AsteriskToken: return a * b;
      case ts.SyntaxKind.BarToken: return a | b;
      case ts.SyntaxKind.AmpersandToken: return a & b;
      case ts.SyntaxKind.CaretToken: return a ^ b;
      case ts.SyntaxKind.LessThanLessThanToken: return a << b;
      case ts.SyntaxKind.GreaterThanGreaterThanToken: return a >> b;
      case ts.SyntaxKind.GreaterThanGreaterThanGreaterThanToken: return a >>> b;
      default: return undefined;
    }
  }
  if (ts.isIdentifier(e)) {
    const decl = targetSymbol(checker.getSymbolAtLocation(e))?.valueDeclaration;
    if (decl === undefined || !ts.isVariableDeclaration(decl) || !isProjectFile(decl.getSourceFile())
      || (ts.getCombinedNodeFlags(decl) & ts.NodeFlags.Const) === 0) return undefined;
    return constValue(decl.initializer, depth + 1);
  }
  return undefined;
}

/** What a plain variable of the project can hold: its initializer and
 * every assignment to it in its file (`|=`, `^=`, `??=`, `||=` add their
 * value; `&=` only clears). Read once per declaration. */
const nameBounds = new Map();
const READING = Symbol("reading");
function nameBound(symbol, dflt, depth) {
  const target = targetSymbol(symbol);
  const decl = target?.valueDeclaration;
  if (decl === undefined || !ts.isVariableDeclaration(decl) || !ts.isIdentifier(decl.name)
    || !isProjectFile(decl.getSourceFile())) return undefined;
  const key = `${dflt}`;
  let byDefault = nameBounds.get(decl);
  if (byDefault === undefined) nameBounds.set(decl, (byDefault = new Map()));
  if (byDefault.has(key)) {
    const known = byDefault.get(key);
    return known === READING ? undefined : known;
  }
  byDefault.set(key, READING);
  const result = followNameBound(decl, target, dflt, depth);
  byDefault.set(key, result);
  return result;
}

function followNameBound(decl, target, dflt, depth) {
  // Issue #72: a bound below the bits the original gives stops a right
  // conversion at its write, so only one plain declaration is followed. A
  // loop's variable (`for (const m of [0o755, 0o644])`, `for .. in`) has
  // no initializer but takes every element; a catch clause's takes the
  // thrown value; a name declared twice (`var m` again) has values the
  // first declaration does not show.
  const list = decl.parent;
  if ((target.declarations?.length ?? 0) > 1 || !ts.isVariableDeclarationList(list)
    || ts.isForOfStatement(list.parent) || ts.isForInStatement(list.parent)) return undefined;
  // No initializer: `undefined` until assigned.
  let bound = decl.initializer === undefined ? dflt : valueBound(decl.initializer, dflt, depth + 1);
  if (bound === undefined) return undefined;
  for (const a of assignmentsIn(decl.getSourceFile())) {
    const left = bare(a.left);
    if (!ts.isIdentifier(left) || targetSymbol(checker.getSymbolAtLocation(left)) !== target) continue;
    const op = a.operatorToken.kind;
    if (op === ts.SyntaxKind.AmpersandEqualsToken) continue;
    const adds = op === ts.SyntaxKind.EqualsToken || op === ts.SyntaxKind.BarEqualsToken
      || op === ts.SyntaxKind.CaretEqualsToken || op === ts.SyntaxKind.QuestionQuestionEqualsToken
      || op === ts.SyntaxKind.BarBarEqualsToken;
    if (!adds) return undefined;
    const b = valueBound(a.right, dflt, depth + 1);
    if (b === undefined) return undefined;
    bound = (bound | b) >>> 0;
  }
  // `m++`, `m--` and destructuring assignments are not in
  // `assignmentsIn`: a prefix or postfix update, or `[m] = ..`, may change
  // it.
  if (updatedElsewhere(decl.getSourceFile(), target)) return undefined;
  return bound;
}

/** Whether `target` is changed in `sf` by `++`/`--` or a destructuring
 * assignment, cached per file. */
const updatedNames = new Map();
function updatedElsewhere(sf, target) {
  if (!updatedNames.has(sf)) {
    const found = new Set();
    const mark = (node) => {
      if (ts.isIdentifier(node)) {
        const s = targetSymbol(checker.getSymbolAtLocation(node));
        if (s !== undefined) found.add(s);
      }
    };
    const visit = (node) => {
      if ((ts.isPrefixUnaryExpression(node) || ts.isPostfixUnaryExpression(node))
        && (node.operator === ts.SyntaxKind.PlusPlusToken || node.operator === ts.SyntaxKind.MinusMinusToken)) {
        mark(bare(node.operand));
      }
      const walk = (n) => {
        // `({ mode } = o)`, `({ mode = 0o777 } = o)`: the name of a
        // shorthand property is the property's symbol; the variable it
        // assigns is the shorthand's value symbol (review of PR #74).
        if (ts.isShorthandPropertyAssignment(n)) {
          const s = targetSymbol(checker.getShorthandAssignmentValueSymbol(n));
          if (s !== undefined) found.add(s);
        }
        mark(n);
        ts.forEachChild(n, walk);
      };
      if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken
        && (ts.isArrayLiteralExpression(node.left) || ts.isObjectLiteralExpression(node.left))) {
        walk(node.left);
      }
      // `for (m of modes)`: a loop over a name declared elsewhere.
      if ((ts.isForOfStatement(node) || ts.isForInStatement(node)) && !ts.isVariableDeclarationList(node.initializer)) {
        walk(node.initializer);
      }
      ts.forEachChild(node, visit);
    };
    visit(sf);
    updatedNames.set(sf, found);
  }
  return updatedNames.get(sf).has(target);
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

/** An interface with nothing but call, construct or index signatures
 * (`interface Compare { (a: number, b: number): number }`) is an alias of
 * what it is. */
function interfaceItem(node) {
  const symbol = checker.getSymbolAtLocation(node.name);
  const type = checker.getDeclaredTypeOfSymbol(symbol);
  if (checker.getPropertiesOfType(type).length === 0) {
    const ty = unnamed(type, node, 0, (t) => convert(t, 1));
    if (ty.kind !== "object") {
      return {
        item: "type_alias",
        name: node.name.text,
        exported: isExported(node),
        type_params: (node.typeParameters ?? []).map((t) => t.name.text),
        ty,
        snippet: snippetOf(node),
      };
    }
  }
  const marks = unsupported.length;
  for (const member of node.members) {
    if (!ts.isPropertySignature(member)) markUnsupported(member, "interface member other than a property");
  }
  const marked = unsupported.slice(marks);
  if (checker.getIndexInfosOfType(type).length > 0 && !node.members.some(ts.isIndexSignatureDeclaration)) {
    markUnsupported(node, "index signature of an extended interface");
  }
  const item = {
    item: "interface",
    name: node.name.text,
    exported: isExported(node),
    type_params: (node.typeParameters ?? []).map((t) => t.name.text),
    fields: laidOut(type, checker.getPropertiesOfType(type).map((p) => fieldOf(p, node))),
    snippet: snippetOf(node),
  };
  interfaceItems.push({ node, item, marked });
  return item;
}

/** The interfaces with what was marked for their methods, for
 * `readObjects`. */
const interfaceItems = [];

/** The interfaces that stand for objects of classes (issue #157): their
 * functions are methods, each a unit that runs those of the classes. Read
 * once every module is, so that nothing before depends on it. */
function readObjects() {
  const known = classObjects({
    ts, checker, sources: files.map((rel) => program.getSourceFile(path.join(root, rel))), bare, targetSymbol, namedSymbol,
    unchangeable, assignedBy, mutating: MUTATING_METHODS, runsAtOnce, isItem, isProjectFile, relOf, spanOf, plainName,
  });
  for (const { node, item, marked } of interfaceItems) {
    const own = known.of(node);
    if (own === undefined) continue;
    item.objects = {
      classes: own.classes,
      changed: own.changed,
      ...(own.lent ? { lent: own.lent } : {}),
      ...(own.refused ? { refused: own.refused.place } : {}),
    };
    if (own.refused) {
      markUnsupported(own.refused.node, `object of a class as the interface ${item.name}: ${own.refused.why}`);
      continue;
    }
    for (const mark of marked) unsupported.splice(unsupported.indexOf(mark), 1);
    item.fields = item.fields.filter((field) => !own.methods.has(field.name));
    item.methods = [...own.methods].map(([name, signature]) => signatureUnit(name, signature));
  }
  for (const [decl, { fn }] of units) {
    decl.parameters?.forEach((param, index) => {
      if (known.kept(param)) fn.params[index].kept = true;
    });
  }
  return known;
}

/** The method an interface's `signature` asks for, one for all the
 * interfaces that inherit it. */
function signatureUnit(name, signature) {
  if (!units.has(signature)) {
    const fn = functionOf(signature, name, false, ts.findAncestor(signature, ts.isTypeElement));
    units.get(signature).method = { function: fn, is_static: false, private: false, mutates_this: false };
  }
  return units.get(signature).method;
}

function errorChain(node) {
  // An unnamed default class (`export default class {..}`, issue #101) has
  // no name to ask the checker about; its declaration gives the same type.
  let type = node.name
    ? checker.getDeclaredTypeOfSymbol(checker.getSymbolAtLocation(node.name))
    : checker.getTypeAtLocation(node);
  const chain = [node.name?.text ?? "default"];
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

/** What the constructor of an error class gives `name` in the end: the source
 * of the value, `constructor.name` for the name of the class that is made
 * (`this.constructor.name`, `new.target.name`), and the statement around it
 * where that decides (`if (code) this.name = "Coded"`). */
function nameSetBy(ctor) {
  let set;
  const visit = (node, statement) => {
    if (ts.isClassLike(node) || (ts.isFunctionLike(node) && !ts.isArrowFunction(node))) return;
    const isPlain = node.parent === statement && ts.isExpressionStatement(statement);
    if (ts.isBinaryExpression(node) && ASSIGNMENTS.has(node.operatorToken.kind)) {
      const target = bare(node.left);
      if (ts.isPropertyAccessExpression(target) && target.name.text === "name" && bare(target.expression).kind === ts.SyntaxKind.ThisKeyword) {
        set = isPlain && node.operatorToken.kind === ts.SyntaxKind.EqualsToken ? nameGiven(bare(node.right)) : statement.getText();
      }
    }
    // `Object.defineProperty(this, "name", { value: "NotFound" })`
    if (ts.isCallExpression(node) && node.expression.getText() === "Object.defineProperty" && node.arguments.length === 3) {
      const [target, key, how] = node.arguments.map(bare);
      if (target.kind === ts.SyntaxKind.ThisKeyword && ts.isStringLiteralLike(key) && key.text === "name") {
        const value = ts.isObjectLiteralExpression(how) ? how.properties.find((p) => ts.isPropertyAssignment(p) && p.name.getText() === "value") : undefined;
        set = isPlain && value ? nameGiven(bare(value.initializer)) : statement.getText();
      }
    }
    ts.forEachChild(node, (child) => visit(child, statement));
  };
  for (const statement of ctor?.body.statements ?? []) visit(statement, statement);
  return set;
}

function nameGiven(e) {
  if (!ts.isPropertyAccessExpression(e) || e.name.text !== "name") return e.getText();
  const of = bare(e.expression);
  if (ts.isMetaProperty(of) || (ts.isPropertyAccessExpression(of) && of.name.text === "constructor"
    && bare(of.expression).kind === ts.SyntaxKind.ThisKeyword)) return "constructor.name";
  const cls = ts.isIdentifier(of) ? declarationOf(namedSymbol(of)) : undefined;
  return cls !== undefined && ts.isClassDeclaration(cls) && cls.name ? JSON.stringify(cls.name.text) : e.getText();
}

/** A class. Its static fields are constants of the module (issue #156),
 * put in `module` after it. */
function classItem(node, module, topLevel) {
  const extendsClause = node.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword);
  const fields = [];
  let constructor = null;
  const methods = [];
  const statics = [];
  const parent = parentClass(node);
  if (parent !== undefined) {
    extendedClasses.add(parent);
    if (isDeclaredOnly(parent)) topLevel.push(extendsClause.types[0].expression);
  }
  // `constructor(public name: string)` declares a field too, before the
  // class's own (issue #157).
  const written = node.members.find((m) => ts.isConstructorDeclaration(m) && m.body);
  for (const [index, param] of (written?.parameters ?? []).entries()) {
    if (!ts.isParameterPropertyDeclaration(param, written)) continue;
    const { name, ty, optional } = paramOf(param, index);
    fields.push({
      name,
      ty,
      optional,
      readonly: hasModifier(param, ts.SyntaxKind.ReadonlyKeyword),
      is_static: false,
      private: hasModifier(param, ts.SyntaxKind.PrivateKeyword),
      initializer: null,
    });
  }
  for (const member of node.members) {
    if (ts.isPropertyDeclaration(member) && hasModifier(member, ts.SyntaxKind.StaticKeyword)) {
      statics.push(staticItem(node, member, topLevel));
    } else if (ts.isPropertyDeclaration(member)) {
      const optional = member.questionToken !== undefined;
      let ty = convert(checker.getTypeAtLocation(member));
      if (optional) ty = withoutUndefined(ty);
      fields.push({
        name: plainName(member.name),
        ty,
        optional,
        readonly: hasModifier(member, ts.SyntaxKind.ReadonlyKeyword),
        is_static: false,
        private: ts.isPrivateIdentifier(member.name) || hasModifier(member, ts.SyntaxKind.PrivateKeyword),
        initializer: member.initializer ? member.initializer.getText() : null,
      });
    } else if (ts.isConstructorDeclaration(member) && member.body) {
      constructor = functionOf(member, "constructor", false);
    } else if ((ts.isMethodDeclaration(member) || ts.isAccessor(member)) && member.body) {
      // The code that reports an error reads the fields.
      if (ts.isGetAccessor(member) && ["name", "message"].includes(plainName(member.name)) && errorChain(node).length > 0
        && !hasModifier(member, ts.SyntaxKind.StaticKeyword)) errorGetters.push(member);
      const fn = functionOf(member, plainName(member.name), false);
      const method = {
        function: fn,
        is_static: hasModifier(member, ts.SyntaxKind.StaticKeyword),
        private: ts.isPrivateIdentifier(member.name) || hasModifier(member, ts.SyntaxKind.PrivateKeyword),
        mutates_this: false,
        ...(ts.isAccessor(member) ? { accessor: ts.isGetAccessor(member) ? "get" : "set" } : {}),
      };
      // The caller may change the object it is given back.
      if (returnsThis(member) && givesOwnClass(member)) {
        method.returns_this = true;
        method.mutates_this = true;
      }
      units.get(member).method = method;
      methods.push(method);
    } else if (!ts.isSemicolonClassElement(member) && !ts.isFunctionLike(member)) {
      markUnsupported(member, "class member");
    } else if (!member.body && !ts.isSemicolonClassElement(member)) {
      markUnsupported(member, "overload signature");
    }
  }
  // Field initializers run too (issue #31): instance ones with every
  // `new`, as part of the constructor's unit (or a unit of their own when
  // there is no constructor), static ones once, with the module's top
  // level (`staticItem`).
  const instanceInits = node.members
    .filter((m) => ts.isPropertyDeclaration(m) && m.initializer !== undefined && !hasModifier(m, ts.SyntaxKind.StaticKeyword))
    .map((m) => m.initializer);
  if (instanceInits.length > 0) {
    const ctor = node.members.find((m) => ts.isConstructorDeclaration(m) && m.body);
    if (ctor !== undefined) {
      const unit = units.get(ctor);
      unit.body = [...instanceInits, ...unit.body];
    } else {
      units.set(node, {
        fn: { name: "constructor", params: [], throws: false },
        facts: null, method: null, body: instanceInits, params: [],
      });
    }
  }
  const item = {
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
  // What a function throws is one Rust type for the whole program, with a
  // variant for each error class and no place for a type argument.
  if (item.type_params.length > 0 && item.error_chain.length > 0) genericErrors.push(node);
  classItems.set(node, item);
  module.items.push(item, ...statics);
}

/** A static field: the constant `Shop.count` of its module, or a function
 * when it holds one that nothing replaces. */
function staticItem(cls, member, topLevel) {
  const name = `${cls.name?.text ?? "default"}.${ts.isPrivateIdentifier(member.name) ? member.name.text : plainName(member.name)}`;
  const exported = isExported(cls) && !ts.isPrivateIdentifier(member.name) && !hasModifier(member, ts.SyntaxKind.PrivateKeyword);
  const init = member.initializer;
  if (init && (ts.isArrowFunction(init) || ts.isFunctionExpression(init)) && !memberAssigned(member)) {
    return functionOf(init, name, exported, member, true);
  }
  const item = constItem(member, member, name, exported);
  // `static last?: string;`: `undefined` until the program assigns it.
  if (!init) item.ty = orUndefined(item.ty);
  if (init) {
    topLevel.push(init);
    constValues.push({ statement: member, code: [init], items: [item], names: [{ decl: member, sources: [{ from: init }] }] });
  }
  return item;
}

/** The variables a file assigns to, by symbol, read once per file. */
const assignedNames = new Map();
function assignedIn(sf) {
  if (assignedNames.has(sf)) return assignedNames.get(sf);
  const found = new Set();
  const visit = (node) => {
    for (const target of assignedBy(node)) if (ts.isIdentifier(bare(target))) found.add(namedSymbol(bare(target)));
    ts.forEachChild(node, visit);
  };
  visit(sf);
  assignedNames.set(sf, found);
  return found;
}

/** The members some file of the program assigns to (`Shop.count = 1`). */
let assignedMembers;
function memberAssigned(decl) {
  if (assignedMembers === undefined) {
    assignedMembers = new Set();
    const visit = (node) => {
      for (const target of assignedBy(node)) {
        const e = bare(target);
        if (!isAccess(e)) continue;
        assignedMembers.add(checker.getSymbolAtLocation(e.name ?? e.argumentExpression)?.valueDeclaration);
        fieldsOf(e.expression, e).forEach((field) => assignedMembers.add(field));
      }
      if (ts.isCallExpression(node)) fieldsWritten(node).forEach((field) => assignedMembers.add(field));
      ts.forEachChild(node, visit);
    };
    for (const rel of files) visit(program.getSourceFile(path.join(root, rel)));
  }
  return assignedMembers.has(decl);
}

/** Whether the program assigns the top-level variable `decl` again. Only
 * its own file can: an import is read-only. */
const reassigned = (decl) => assignedIn(decl.getSourceFile()).has(checker.getSymbolAtLocation(decl.name));

/** `ty` with `undefined` among its values (once). */
function orUndefined(ty) {
  if (ty.kind === "any" || ty.kind === "unknown" || ty.kind === "undefined") return ty;
  const types = ty.kind === "union" ? ty.types : [ty];
  return types.some((t) => t.kind === "undefined") ? ty : { kind: "union", types: [...types, { kind: "undefined" }] };
}

const DECLARED_TWICE = "top-level var declared more than once";
/** Whether a `var` or a pattern makes the name of `decl` a second time. */
const isDeclaredTwice = (decl) => (checker.getSymbolAtLocation(decl.name)?.declarations ?? [])
  .filter((d) => ts.isVariableDeclaration(d) || ts.isBindingElement(d)).length > 1;
/** The most names of one pattern that are converted: each of them is written
 * with the names of all. */
const MAX_BOUND = 100;

/** A variable of a module's top level (issue #155): a `const`, `let` or
 * `var` is one item, a destructuring one for each name it binds. A `let`
 * the program never assigns again is as good as a `const`; another one is
 * state, as a `const` some code changes in place is. The first values are
 * top-level code. */
function topLevelVariable(statement, decl, module, topLevel) {
  const { flags } = statement.declarationList;
  const isConst = (flags & ts.NodeFlags.Const) !== 0;
  const init = decl.initializer;
  const refuse = (construct) => {
    markUnsupported(statement, construct);
    if (init) topLevel.push(init);
  };
  if ((flags & ts.NodeFlags.Using) !== 0) return refuse("top-level using");
  if (!ts.isIdentifier(decl.name)) return topLevelPattern(statement, decl, module, topLevel);
  if (isDeclaredTwice(decl)) return refuse(DECLARED_TWICE);
  const changes = !isConst && reassigned(decl);
  if (init && (ts.isArrowFunction(init) || ts.isFunctionExpression(init)) && !changes) {
    module.items.push(functionOf(init, decl.name.text, isExported(statement), statement, true));
    return;
  }
  const item = constItem(statement, decl);
  item.mutated = changes;
  // `let path: string;`: `undefined` until the program assigns it.
  if (!isConst && !init) item.ty = orUndefined(item.ty);
  module.items.push(item);
  if (init) {
    topLevel.push(init);
    constValues.push({ statement, code: [init], items: [item], names: [{ decl, sources: [{ from: init }] }] });
  }
}

/** `const [a, b = 1] = ..`, `let { x, y: { z }, ...rest } = ..`: an item for
 * each name, `pattern` naming them all when there are several, since one
 * value is computed for them together. */
function topLevelPattern(statement, decl, module, topLevel) {
  const code = [decl.initializer];
  const bound = [];
  // `sources`: the expressions the pattern's value may come from, each with
  // the first property on the way to it, the part of the pattern that takes
  // that (`by`), and the next property.
  const names = new Map();
  const walk = (pattern, sources) => {
    pattern.elements.forEach((el, index) => {
      if (ts.isOmittedExpression(el)) return;
      if (el.propertyName && ts.isComputedPropertyName(el.propertyName)) code.push(el.propertyName.expression);
      if (boundAccessors(el).length > 0 || boundFields(el).length > 0) code.push(el);
      else if (el.initializer) code.push(el.initializer);
      const name = el.propertyName ?? el.name;
      const key = ts.isArrayBindingPattern(pattern) ? String(index) : ts.isComputedPropertyName(name) ? null : name.text;
      const from = sources.map((source) => (source.key === undefined ? { from: source.from, key, by: el }
        : { ...source, next: source.next === undefined ? key : source.next }));
      if (el.initializer) from.push({ from: el.initializer });
      // `...rest` is a new value.
      if (el.dotDotDotToken) from.length = 0;
      if (ts.isIdentifier(el.name)) {
        bound.push(el);
        names.set(el, from);
      } else walk(el.name, from);
    });
  };
  walk(decl.name, [{ from: decl.initializer }]);
  topLevel.push(...code);
  const refused = bound.some(isDeclaredTwice) ? DECLARED_TWICE
    : bound.length > MAX_BOUND ? `top-level destructuring that binds more than ${MAX_BOUND} names` : undefined;
  if (refused !== undefined) {
    markUnsupported(statement, refused);
    return;
  }
  // `const { floor } = Math`, `const { readFileSync } = fs`: another name
  // for the runtime's function, as an import gives it. Its calls are read
  // where they are.
  const runtime = bound.filter((el) => namesRuntimeFunction(decl.initializer, el));
  if (runtime.length > 0) {
    const names = runtime.map((el) => el.name.text).join(", ");
    notes.push(`${relOf(decl.getSourceFile())}:${spanOf(statement).line}: ${names}: 런타임 함수를 꺼낸 이름이라 상수로 두지 않습니다. 쓰는 자리에서 그 함수를 부릅니다`);
  }
  const kept = bound.filter((el) => !runtime.includes(el));
  if (bound.length === 0) markUnsupported(statement, "top-level destructuring that binds no name");
  const modes = kept.length > 0 ? fileModesOf(code) : [];
  const items = kept.map((el) => {
    const item = constItem(statement, el);
    item.mutated = reassigned(el);
    if (mayBeMissing(el)) item.ty = orUndefined(item.ty);
    if (kept.length > 1) item.pattern = kept.map((k) => k.name.text);
    // One function computes the value for all of them.
    if (modes.length > 0) item.file_modes = modes;
    return item;
  });
  module.items.push(...items);
  if (items.length > 0) constValues.push({ statement, code, items, names: kept.map((el) => ({ decl: el, sources: names.get(el) })) });
}

/** Whether the name `el` takes a function out of a runtime object: a
 * module of Node's (`any`, but for what `node.d.ts` declares) or a global. */
function namesRuntimeFunction(from, el) {
  from = bare(from);
  if (!ts.isIdentifier(from)) return false;
  const decl = declarationOf(checker.getSymbolAtLocation(from));
  const imported = decl && importDeclarationOf(decl);
  if (imported ? imported.moduleSpecifier.text.startsWith(".") : isProjectFile(decl?.getSourceFile())) return false;
  const type = checker.getTypeAtLocation(el.name);
  if (checker.getSignaturesOfType(type, ts.SignatureKind.Call).length > 0) return true;
  return (type.flags & ts.TypeFlags.Any) !== 0 && !isProcessObject(from);
}

/** Whether nothing may be there for the name `el`, which the checker does
 * not say: past the end of an array (not a tuple), or a key a dictionary
 * may lack. `const [, path] = process.argv.slice(2)` has a `path` that is
 * `string` to the checker and `undefined` to the program. */
function mayBeMissing(el) {
  if (el.initializer !== undefined || el.dotDotDotToken !== undefined) return false;
  const whole = checker.getTypeAtLocation(el.parent);
  if (whole.flags & ts.TypeFlags.Any) return false;
  if (ts.isArrayBindingPattern(el.parent)) return !checker.isTupleType(whole);
  const key = el.propertyName ?? el.name;
  if (ts.isComputedPropertyName(key)) return true;
  return checker.getPropertyOfType(whole, key.text) === undefined;
}

/** An IR constant: `decl` is a variable, a name in a destructuring or a
 * static field. */
function constItem(statement, decl, name = decl.name.text, exported = isExported(statement)) {
  const init = ts.isBindingElement(decl) ? undefined : decl.initializer;
  let literal = null;
  if (init) {
    if (ts.isStringLiteral(init) || ts.isNoSubstitutionTemplateLiteral(init)) literal = init.text;
    else if (ts.isNumericLiteral(init)) literal = Number(init.text);
    else if (ts.isPrefixUnaryExpression(init) && init.operator === ts.SyntaxKind.MinusToken && ts.isNumericLiteral(init.operand)) literal = -Number(init.operand.text);
    else if (init.kind === ts.SyntaxKind.TrueKeyword) literal = true;
    else if (init.kind === ts.SyntaxKind.FalseKeyword) literal = false;
  }
  const item = {
    item: "const",
    name,
    exported,
    ty: convert(checker.getTypeAtLocation(decl.name)),
    literal,
    // Set below when some code changes the value in place.
    mutated: false,
    snippet: snippetOf(statement),
  };
  // A constant holding a function made by a call (`withLock((p) =>
  // writeFileSync(..))`) is that function in Rust (issue #43).
  const modes = init ? fileModesOf(init) : [];
  if (modes.length > 0) item.file_modes = modes;
  constItems.set(decl, item);
  return item;
}

/** The source file a relative import names, as bundlers and tsc
 * (`moduleResolution: bundler`) find it: the path as written (`./a.ts`),
 * then with `.ts` (`./lib/math`), then `index.ts` in that folder
 * (`./lib`), then a `.js` path as its `.ts` source (`./lib/math.js`).
 * `undefined` when none is a source file. */
function resolveImport(rel) {
  const candidates = [rel, `${rel}.ts`, `${rel}/index.ts`];
  if (rel.endsWith(".js")) candidates.push(`${rel.slice(0, -3)}.ts`);
  return candidates.find((c) => files.includes(c));
}

function importOf(node, fromFile) {
  const from = (node.moduleSpecifier ?? requiredBy(node)).text;
  let file = null;
  if (from.startsWith(".")) {
    const target = path.resolve(path.dirname(path.join(root, fromFile)), from);
    if (!inside(target, root)) {
      markUnsupported(node, "import from outside the source folder");
    } else {
      const rel = path.relative(root, target).split(path.sep).join("/");
      const found = resolveImport(rel);
      // An unresolved import keeps no file: convert stops with a usage
      // error naming it (Rust side), instead of following a missing module.
      if (found === undefined) markUnsupported(node, "import of a file that is not a .ts source");
      else file = found;
    }
  } else if (isPackage(from)) {
    markUnsupported(node, "import from a package");
  }
  const clause = node.importClause;
  const typeOnly = clause?.isTypeOnly ?? false;
  // The types of the frontend do not have what `node:timers/promises` gives.
  if (from.endsWith("/promises") && !PROMISING_MODULES.has(from) && !from.startsWith(".") && !typeOnly) {
    markUnsupported(node, `${ASYNC_OUTSIDE_V1} (${from})`);
  }
  const names = [];
  // `import fs = require("fs")`
  if (ts.isImportEqualsDeclaration(node)) names.push({ name: "*", alias: node.name.text, type_only: node.isTypeOnly });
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
  // Code that runs at the top level: the statements and the first values
  // of variables (functions are units of their own).
  const topLevel = [];
  const statements = [];
  for (const statement of sf.statements) {
    // No value to convert; the places that read the name are listed.
    if (isAmbient(statement) && !ts.isEnumDeclaration(statement) && !ts.isModuleDeclaration(statement)) continue;
    if (ts.isImportDeclaration(statement) || requiredBy(statement)) {
      module.imports.push(importOf(statement, rel));
    } else if (ts.isTypeAliasDeclaration(statement)) {
      module.items.push(aliasItem(statement));
    } else if (ts.isInterfaceDeclaration(statement)) {
      module.items.push(interfaceItem(statement));
    } else if (ts.isClassDeclaration(statement)) {
      if (hasModifier(statement, ts.SyntaxKind.DefaultKeyword)) markUnsupported(statement, "export default");
      if (hasModifier(statement, ts.SyntaxKind.AbstractKeyword)) markUnsupported(statement, "abstract class");
      classItem(statement, module, topLevel);
    } else if (ts.isFunctionDeclaration(statement)) {
      if (!statement.body) {
        markUnsupported(statement, "overload signature");
        continue;
      }
      if (hasModifier(statement, ts.SyntaxKind.DefaultKeyword)) markUnsupported(statement, "export default");
      // `export default function () {..}` has no name (issue #101): it is
      // `default`, as the class beside it.
      module.items.push(functionOf(statement, statement.name?.text ?? "default", isExported(statement), undefined, true));
    } else if (ts.isVariableStatement(statement)) {
      for (const decl of statement.declarationList.declarations) topLevelVariable(statement, decl, module, topLevel);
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
      topLevel.push(statement);
      statements.push(statement);
    }
  }
  topLevelBodies.push(topLevel);
  const markValues = (node) => {
    if (losesPromises(node)) markFileOperationOnce(node, "fs.promises as a value");
    else markFsWriteValue(node);
    ts.forEachChild(node, markValues);
  };
  markValues(sf);
  const modes = fileModesOf(statements);
  if (modes.length > 0) module.file_modes = modes;
  return module;
}

/** What kept functions hold a copy of, for the report. */
const copied = [];
const noteCopy = (node, name) => copied.push(`${relOf(node.getSourceFile())}:${spanOf(node).line} ${name}`);

/** The function values of the program (issue #158). */
const order = runOrder({ checker, runsAtOnce: (fn) => runsAtOnce(fn, true) });
const callbacks = functionValues({
  ts, checker, units, assignments: ASSIGNMENTS, assignedBy, mutating: MUTATING_METHODS, scan: scanUnit, bare, convertSignature,
  resolvedDeclaration, targetSymbol, unchangeable, parentClass, isProjectFile, isLibFile, libraryCall, markUnsupported, note: noteCopy, excerptOf, order,
  isObject: (type) => byInterface.isObject(type),
  files: program.getSourceFiles().filter(isProjectFile),
});
/** The unit a call goes to: a function's, or a function type's own. */
const unitOf = (callee) => units.get(callee) ?? callee;

const notes = [];
const modules = files.map(moduleOf);
// The name a class that extends an error class has without one of its own.
for (const cls of extendedClasses) {
  const item = classItems.get(cls);
  const set = item?.error_chain.length > 0 ? nameSetBy(cls.members.find((m) => ts.isConstructorDeclaration(m) && m.body)) : undefined;
  if (set !== undefined) item.sets_name = set;
}
const byInterface = readObjects();

// Scanning resolves calls to known units only, so it waits until every
// module is read: a call to a function declared later in the file, or in
// a module read later, counts too.
for (const [decl, unit] of units) unit.facts = scanUnit(unit.body, unit.params, ts.isFunctionLike(decl) ? decl : undefined);
const topLevelFacts = topLevelBodies.map((body) => scanUnit(body, []));
for (const [decl, unit] of units) callbacks.read(unit.body, decl);
for (const body of topLevelBodies) callbacks.read(body, undefined);
// A call through an interface may run the method of any of its classes, and
// gives what that one gives.
const behind = new Map();
for (const { signature, methods } of byInterface.implementations()) {
  const { fn, facts } = units.get(signature);
  behind.set(signature, methods);
  callbacks.takeAlike(signature, methods);
  for (const decl of methods) {
    facts.gives.push({ who: "this", from: decl, copy: false, args: fn.params.map((param) => ({ v: { who: param.name, copy: false } })) });
    for (const known of [facts.calls, facts.callees, facts.thisCallees]) known.add(decl);
    fn.params.forEach((param, index) => facts.argUses.push({ who: param.name, decl, index }));
  }
}
// A class whose `new` runs only its field initializers runs its parent's
// construction too: the implicit `super()` (issue #35).
for (const [decl, unit] of units) {
  if (!ts.isClassDeclaration(decl)) continue;
  const parent = parentClass(decl);
  const target = parent && constructionUnit(parent);
  if (target !== undefined) {
    unit.facts.calls.add(target);
    unit.facts.callees.add(target);
  }
}

/** Whether the callee changes what its `index`-th argument refers to (a
 * rest parameter takes every later argument). */
function changesArgument(decl, index) {
  const params = unitOf(decl).fn.params;
  const param = index < params.length ? params[index] : params[params.length - 1];
  return param !== undefined && (index < params.length || param.rest) && param.mutated;
}

/** Whether a unit passes `who` where a callee changes it. */
function passesToChange(facts, who) {
  return facts.argUses.some((use) => use.who === who && changesArgument(use.decl, use.index));
}

// What changes a part of a parameter that a function gave changes what the
// function was called with (`const t = byId(todos, 1); t.done = true;`).
const handedOutSurely = handOuts(true);
const calleeNumbers = new Map(); // a function type (`callbacks.called`) has no place in a file
for (const facts of [...[...units.values(), ...callbacks.literals()].map((u) => u.facts), ...topLevelFacts]) {
  // What was walked for each way to change something: all uses share it.
  const walked = new Map();
  const passed = new Map();
  for (const { v, callee, index } of facts.givenUses) {
    if (!calleeNumbers.has(callee)) calleeNumbers.set(callee, calleeNumbers.size);
    const way = `${calleeNumbers.get(callee)}:${index}`;
    if (!walked.has(way)) walked.set(way, new Map());
    for (const part of changedArguments(v, walked.get(way))) {
      if (callee === undefined) tellChange(facts, part);
      else if (index === undefined) tellCall(facts, part, callee);
      else {
        for (const who of owners(part)) if (unseen(passed, who, way)) facts.argUses.push({ who, decl: callee, index });
      }
    }
  }
}

// Uncaught throws, and changes to `this` or parameters, flow up through
// calls until nothing changes.
for (let changed = true; changed;) {
  changed = callbacks.spread();
  for (const { fn, facts, method } of [...units.values(), ...callbacks.literals()]) {
    if (!fn.throws && (facts.throws || [...facts.callees].some((d) => unitOf(d).fn.throws))) {
      fn.throws = true;
      changed = true;
    }
    if (method && !method.is_static && !method.mutates_this
      && (facts.thisMutated || [...facts.thisCallees].some((d) => unitOf(d).method?.mutates_this)
        || passesToChange(facts, "this"))) {
      method.mutates_this = true;
      changed = true;
    }
    for (const param of fn.params) {
      const callees = facts.paramCallees.get(param.name) ?? new Set();
      if (!param.mutated && (facts.mutated.has(param.name) || [...callees].some((d) => unitOf(d).method?.mutates_this)
        || passesToChange(facts, param.name))) {
        param.mutated = true;
        changed = true;
      }
    }
  }
}

callbacks.finish();

/** The module constants some code changes in place: directly (`own`), by
 * calling a method on one that changes `this`, or by passing one where a
 * callee changes its parameter. */
function changesOf(facts, own = facts.constsMutated) {
  const changes = new Set(own);
  for (const [decl, callees] of facts.constCallees) {
    if ([...callees].some((d) => unitOf(d).method?.mutates_this)) changes.add(decl);
  }
  for (const use of facts.argUses) {
    if (typeof use.who !== "string" && changesArgument(use.decl, use.index)) changes.add(use.who);
  }
  return changes;
}
/** Whether `seen` has not `key` for `of` yet; it has it then. */
function unseen(seen, of, key) {
  if (!seen.has(of)) seen.set(of, new Set());
  return !seen.get(of).has(key) && seen.get(of).add(key) !== undefined;
}

/** What each unit gives that is there without it: the top-level values
 * (`values`) and, for a method or a getter, a part of its own object
 * (`self`); `true` where it is a new array of the elements. `params` has
 * the parameters it gives a part of, by index: whether as such an array
 * (`copy`), and whether an element of them (`deep`). `sure`: without what is
 * not known to be there (`unsure`). */
function handOuts(sure) {
  const out = new Map([...units.keys()].map((decl) => [decl, { values: new Map(), self: undefined, params: new Map() }]));
  for (let changed = true; changed;) {
    changed = false;
    for (const [decl, { facts, fn }] of units) {
      const handsOut = out.get(decl);
      const add = (who, copy, deep) => {
        if (who === "this") {
          if (hasModifier(decl, ts.SyntaxKind.StaticKeyword)) return;
          if (handsOut.self === undefined || (handsOut.self && !copy)) {
            handsOut.self = copy;
            changed = true;
          }
        } else if (constItems.has(who) && (!handsOut.values.has(who) || (handsOut.values.get(who) && !copy))) {
          handsOut.values.set(who, copy);
          changed = true;
        } else if (typeof who === "string") {
          const index = fn.params.findIndex((p) => p.name === who);
          const had = handsOut.params.get(index);
          if (index < 0 || fn.params[index].rest || (had !== undefined && (copy || !had.copy) && (!deep || had.deep))) return;
          handsOut.params.set(index, { copy: copy && (had?.copy ?? true), deep: deep || had?.deep === true });
          changed = true;
        }
      };
      const seen = new Map();
      const addAll = ({ who, from, copy, deep, inner, unsure, loose, args }) => {
        if (sure && unsure) return;
        if (from === undefined) return add(who, copy, inner === true);
        const { values, self, params } = out.get(from);
        for (const [value, copied] of values) add(value, copy || (copied && !deep));
        if (self !== undefined && !(sure && loose)) add(who, copy || (self && !deep), true);
        if (args === undefined || params.size === 0 || !unseen(seen, args, `${copy} ${deep}`)) return;
        for (const [index, given] of params) {
          const v = args[index]?.v;
          if (v !== undefined) addAll({ ...v, copy: copy || (!deep && (given.copy || (v.copy && !given.deep))), inner: v.inner || deep || given.deep });
        }
      };
      facts.gives.forEach(addAll);
    }
  }
  return out;
}
const handedOutBy = handOuts(false);
const allFacts = [...[...units.values()].map((u) => u.facts), ...topLevelFacts];
for (const facts of allFacts) {
  for (const decl of changesOf(facts)) if (constItems.has(decl)) constItems.get(decl).mutated = true;
}
refuseSecondNames();

/** What a function gives is a value of its own in Rust. Where it is a
 * top-level value, a static field or a part of its object to JavaScript, a
 * change of it (`getStore().open = true`, `box.items.push(1)`) would be lost.
 * A changing method that gives a class instance gives a `&mut` to it. */
function refuseLostChanges() {
  const changed = new Set();
  const inside = new Set();
  const none = new Set();
  for (const facts of allFacts) {
    for (const decl of facts.constsMutated) changed.add(decl);
    // How deep a method or a function that is given the object goes is not known.
    for (const decl of [...facts.constsInside, ...changesOf(facts, none)]) inside.add(decl);
  }
  for (const decl of units.keys()) {
    if (!changed.has(decl) && !inside.has(decl)) continue;
    const { values, self } = lostOf(decl, handedOutBy, inside.has(decl));
    if (values.length === 0 && !self) continue;
    for (const value of values) constItems.get(value).mutated = true;
    markUnsupported(decl, "returned top-level value or field that the caller changes");
  }
}
refuseLostChanges();

/** The arguments that a change of `v`, which a function gave, changes too,
 * as `value` has them: `todos` for the `done` of `byId(todos, 1)`. Not those
 * of the calls in `seen`. */
function changedArguments(v, seen = new Map()) {
  const found = [];
  const go = ({ from, unsure, shared, args, before }, deep) => {
    if (from === undefined || unsure || shared) return;
    const { self, params } = handedOutSurely.get(from);
    if (args !== undefined && params.size > 0 && unseen(seen, args, deep)) {
      for (const [index, given] of params) {
        const part = args[index]?.v;
        if (part === undefined || (!deep && (given.copy || (part.copy && !given.deep)))) continue;
        const inner = deep || given.deep;
        found.push({ ...part, copy: false, inner: part.inner || inner, deep: part.deep || inner });
        go(part, part.deep || inner);
      }
    }
    if (self !== undefined && (!self || deep) && before !== undefined) go(before, true);
  };
  go(v, v.deep);
  return found;
}

/** Of what `decl` gives, by `handedOut`, what loses a change its caller
 * makes (`inside`: to an element of it too). */
function lostOf(decl, handedOut, inside) {
  const { method } = units.get(decl);
  const borrows = method && !method.is_static && method.mutates_this && givesClass(decl);
  const { values, self, params } = handedOut.get(decl);
  return {
    values: [...values].filter(([, copy]) => !copy || inside).map(([value]) => value),
    self: !borrows && self !== undefined && (!self || inside),
    params: borrows ? [] : [...params].filter(([, { copy }]) => !copy || inside).map(([index]) => index),
  };
}

/** The changes of `refuseLostChanges` that are sure, each where it is made:
 * the prompt says there what to change instead. */
function copyChanges() {
  const found = new Map();
  for (const { v, at, callee, index } of allFacts.flatMap((facts) => facts.givenUses)) {
    if (callee !== undefined && !(index === undefined ? unitOf(callee).method?.mutates_this : changesArgument(callee, index))) continue;
    // What one of the arguments gave is a copy too (`inner(byId(todos, 1))`).
    const copies = [v, ...changedArguments(v)].filter((part) => part.from !== undefined && !part.unsure && !part.shared);
    // And in `theBank().get(id).pay(5)` what `theBank` gave.
    for (const first of copies) for (let given = first, whole = true; given !== undefined && whole; given = given.before) {
      const lost = (decl) => {
        const { values, self, params } = lostOf(decl, handedOutSurely, given !== first || first.deep);
        // Not of an argument that only this call has (`first([a, b])`).
        const inside = given !== first || first.deep;
        const kept = params.filter((i) => given.args?.[i] !== undefined && isKept(given.args[i].node, inside || handedOutSurely.get(decl).params.get(i).deep));
        return { values, self, kept, any: values.length > 0 || self || kept.length > 0 };
      };
      const { values, self, kept, any } = lost(given.from);
      whole = self;
      // Through an interface, whichever class the object is of.
      const through = behind.get(given.from);
      if (!any || (through && !through.every((decl) => lost(decl).any))) continue;
      const { fn } = units.get(given.from);
      const change = {
        file: relOf(at.getSourceFile()), line: spanOf(at).line, from: fn.name,
        values: values.map((value) => ({ file: relOf(value.getSourceFile()), name: constItems.get(value).name })), of_object: self,
        ...(kept.length > 0 ? { of_params: kept.map((i) => fn.params[i].name) } : {}),
        ...(through ? { by_interface: true } : {}),
      };
      found.set(JSON.stringify(change), change);
    }
  }
  return [...found.values()].sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.line - b.line));
}
const changedCopies = copyChanges();

/** Whether something else than the call has the value of its argument `e`
 * after it, or what is in it (`inside`). What the call gives takes its place
 * in `tree = insert(tree, 1)`. */
function isKept(e, inside) {
  let call = e.parent;
  while (bare(call.parent) !== call.parent) call = call.parent;
  const { parent } = call;
  if (ts.isBinaryExpression(parent) && parent.operatorToken.kind === ts.SyntaxKind.EqualsToken && parent.right === call && sameText(parent.left, bare(e))) return false;
  return isNamed(e, inside);
}

/** Whether a name has the value of `e`, or what is in it (`inside`):
 * `state.todos` and `groups.get("a")`, not `rows.slice()`, `JSON.parse(text)`
 * or what a function made (`load().rows`). */
function isNamed(e, inside) {
  e = bare(e);
  if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) return isNamed(e.expression, true);
  if (!ts.isCallExpression(e)) return ts.isIdentifier(e) || e.kind === ts.SyntaxKind.ThisKeyword;
  const on = ts.isPropertyAccessExpression(e.expression) ? e.expression.expression : undefined;
  const own = resolvedDeclaration(e);
  if (own !== undefined) {
    const { values, self, params } = handedOutSurely.get(own);
    const there = (copy) => !copy || inside;
    if ([...values.values()].some(there)) return true;
    if (on !== undefined && units.get(own).method?.returns_this) return isNamed(on, inside);
    return (on !== undefined && self !== undefined && there(self) && isNamed(on, true))
      || [...params].some(([i, { copy, deep }]) => e.arguments[i] !== undefined && there(copy) && isNamed(e.arguments[i], inside || deep));
  }
  if (on === undefined) return false;
  const method = e.expression.name.text;
  if (e.arguments.length > 0 && ((isGlobalName(on, "Object") && ["values", "entries"].includes(method)) || (isGlobalName(on, "Array") && method === "from"))) {
    return inside && (e.arguments.length === 1 || madeBy(e) === "part") && isNamed(e.arguments[0], true);
  }
  if (!isCollectionMethod(e.expression.name) || !(givesPart(e) || (MAPPING_METHODS.has(method) && madeBy(e) === "part"))) return false;
  if (COPYING_METHODS.has(method)) return inside && isNamed(on, true);
  return isNamed(on, inside || !SAME_METHODS.has(method));
}

/** Whether a function gives an instance of a project class that is no error,
 * maybe `null` or `undefined`. */
function givesClass(decl) {
  const type = checker.getNonNullableType(returnedType(decl));
  const cls = declarationOf((type.isThisType ? checker.getBaseConstraintOfType(type) : type)?.symbol);
  return cls !== undefined && ts.isClassDeclaration(cls) && isProjectFile(cls.getSourceFile()) && errorChain(cls).length === 0;
}

/** The top-level values the value of `e` is, or is a part of: `root`, the
 * first property on the way (`null` for one only the running program
 * knows), whether it is a new array of the elements (`copy`), whether the
 * root lost it (`taken`, `queue.shift()`) and whether it is so as what a
 * function gives of its argument (`handed`, `same(rows)`). */
function partsOf(e) {
  e = bare(e);
  if (unchangeable(checker.getTypeAtLocation(e))) return [];
  if (ts.isConditionalExpression(e)) return [...partsOf(e.whenTrue), ...partsOf(e.whenFalse)];
  if (ts.isBinaryExpression(e) && EITHER_SIDE.has(e.operatorToken.kind)) return [...partsOf(e.left), ...partsOf(e.right)];
  const inside = (parts, key) => parts.map((p) => ({ ...p, key: p.key === undefined ? key : p.key, copy: false }));
  const copied = (parts) => inside(parts, null).map((p) => ({ ...p, copy: true }));
  // What a project function, or a method or a getter of `receiver`, gives.
  const handedOut = (decl, receiver, args = []) => {
    const { values, self, params } = handedOutBy.get(decl) ?? { values: [], params: [] };
    const parts = [...values].map(([value, copy]) => ({ root: value, key: null, copy }));
    if (self !== undefined) parts.push(...inside(partsOf(receiver), null).map((p) => ({ ...p, copy: self })));
    // `const t = byId(todos, 1)`
    for (const [index, { copy, deep }] of params) {
      if (index >= args.length || args.slice(0, index + 1).some(ts.isSpreadElement)) continue;
      const given = partsOf(args[index]).map((p) => ({ ...p, handed: true }));
      // `same(row)` is `row` itself, not a part of it.
      if (!deep && !copy) parts.push(...given);
      else inside(given, null).forEach((p, i) => parts.push({ ...p, copy: copy || (given[i].copy && !deep) }));
    }
    return parts;
  };
  const isAccess = ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e);
  const name = ts.isIdentifier(e) ? e : isAccess ? e.name ?? e.argumentExpression : undefined;
  const symbol = name && targetSymbol(ts.isIdentifier(e) ? namedSymbol(e) : checker.getSymbolAtLocation(name));
  // Also `data.rooms` of `import * as data`.
  if (constItems.has(symbol?.valueDeclaration)) return [{ root: symbol.valueDeclaration, copy: false }];
  if (isAccess) {
    if (symbol !== undefined && symbol.flags & ts.SymbolFlags.Accessor) return handedOut(getterOf(e), e.expression);
    const known = ts.isIdentifier(name) && e.name === name || ts.isStringLiteralLike(name) || ts.isNumericLiteral(name);
    return inside(partsOf(e.expression), known ? name.text : null);
  }
  if (ts.isArrayLiteralExpression(e)) return e.elements.filter(ts.isSpreadElement).flatMap((x) => copied(partsOf(x.expression)));
  if (!ts.isCallExpression(e)) return [];
  if (handlesRejection(e)) return partsOf(e.expression.expression);
  const own = resolvedDeclaration(e);
  // `const same = table.addRow(1)`, whose method returns `this`.
  if (own !== undefined && ts.isMethodDeclaration(own) && returnsThis(own)) return partsOf(e.expression.expression);
  if (own !== undefined) return handedOut(own, e.expression.expression, e.arguments);
  const { name: called, args: [first] } = libraryCall(e);
  if (first !== undefined && (called === "Object.values" || called === "Object.entries")) return copied(partsOf(first));
  if (first !== undefined && called === "Object.assign") return partsOf(first);
  if (!ts.isPropertyAccessExpression(e.expression)) return [];
  const { expression: receiver, name: { text: method } } = e.expression;
  if (e.arguments.length > 0 && isGlobalName(receiver, "Array") && method === "from") return copied(partsOf(e.arguments[0]));
  if (SAME_METHODS.has(method)) return partsOf(receiver);
  if (["find", "findLast", "at", "get", "next"].includes(method)) return inside(partsOf(receiver), null);
  const taken = (parts) => parts.map((p) => ({ ...p, taken: true }));
  if (method === "shift" || method === "pop") return taken(inside(partsOf(receiver), null));
  if (method === "splice") return taken(copied(partsOf(receiver)));
  // `rows.reduce((a, b) => (a.n > b.n ? a : b))` gives one of them.
  if (ACCUMULATING_METHODS.has(method)) return accumulatesElement(e) ? inside(partsOf(receiver), null) : [];
  return COPYING_METHODS.has(method) && method !== "map" && method !== "flatMap" ? copied(partsOf(receiver)) : [];
}

/** Whether `node` has the top-level value `root` only to read its member
 * `key`. */
function readsOnly(node, root, key) {
  if (ts.isIdentifier(node) && namedSymbol(node)?.valueDeclaration === root) {
    // Also `data.store` of `import * as data`.
    let at = node.parent.name === node && ts.isPropertyAccessExpression(node.parent) ? node.parent : node;
    while (bare(at.parent) !== at.parent) at = at.parent;
    const { parent } = at;
    if (ts.isPropertyAccessExpression(parent)) return parent.name.text === key;
    const index = ts.isElementAccessExpression(parent) && parent.expression === at ? parent.argumentExpression : undefined;
    return index !== undefined && ts.isLiteralExpression(index) && index.text === key;
  }
  return ts.forEachChild(node, (child) => !readsOnly(child, root, key)) !== true;
}

/** Whether a function in `node` may run after `node` did. */
function holdsLater(node) {
  if (ts.isFunctionLike(node) && !runsAtOnce(node)) return true;
  return ts.forEachChild(node, holdsLater) ?? false;
}

/** Whether `fn` is the callback of one of `CALLING_METHODS` and runs only
 * before that returns. An `async` one or a generator goes on later. `isGuess`
 * takes the name for it where the receiver has no type of an array
 * (`process.argv.slice(2)`, a value of type `any`). */
function runsAtOnce(fn, isGuess = false) {
  const call = fn.parent;
  if (hasModifier(fn, ts.SyntaxKind.AsyncKeyword) || fn.asteriskToken || !ts.isCallExpression(call) || call.arguments[0] !== fn
    || !ts.isPropertyAccessExpression(call.expression) || !CALLING_METHODS.has(call.expression.name.text)) return false;
  const receiver = checker.getTypeAtLocation(call.expression.expression);
  const collection = ["Map", "Set"].includes(receiver.symbol?.name) && isLibFile(receiver.symbol.declarations?.[0]?.getSourceFile());
  return collection || checker.isArrayType(receiver) || checker.isTupleType(receiver) || (isGuess && ((receiver.flags & ts.TypeFlags.Any) !== 0 || checker.isArrayLikeType(receiver)));
}

/** Two top-level names for one object (`let tail = head`, `const { todos }
 * = store`) are two values in Rust. That is the same while nothing changes
 * the object, or while only one of them is used; else the second name is
 * refused, and the first is state. A change of the container alone leaves
 * its parts as they are (`rows.push(..)` beside `const best = rows[0]`). So
 * does a change made before there are two names: while the first value is
 * computed (`const sorted = names.sort()`), or by top-level code above. */
function refuseSecondNames() {
  const links = [];
  // `const { [key]: b } = Shop` names one of the fields, no one knows which:
  // `b` goes with all of them. Such names share one set, for with a link
  // from each name to each field 600 of both took 20 s.
  const bundles = new Map();
  const ids = new Map();
  const bundleOf = (decls) => {
    for (const decl of decls) if (!ids.has(decl)) ids.set(decl, ids.size);
    const id = decls.map((decl) => ids.get(decl)).join();
    if (!bundles.has(id)) bundles.set(id, new Set(decls));
    return bundles.get(id);
  };
  for (const value of constValues) {
    for (const { decl, sources } of value.names) {
      const type = checker.getTypeAtLocation(decl.name);
      if (unchangeable(type) || type.getCallSignatures().length > 0) continue;
      // Two names of one object in Rust too (issue #157).
      if (byInterface.isObject(type)) continue;
      for (const { from, key: first, by, next } of sources) {
        // `const { items } = Shop` names the constant `Shop.items`.
        const fields = by === undefined ? [] : boundFields(by).filter((d) => constItems.has(d));
        const key = fields.length > 0 ? next : first;
        const parts = fields.length > 0 ? [{ of: bundleOf(fields) }] : partsOf(from).filter((part) => part.root !== decl).map((part) => ({ ...part, of: bundleOf([part.root]) }));
        for (const part of parts) {
          if (part.copy && key === undefined) continue;
          links.push({ decl, value, codes: fields.length > 0 ? [from, by] : [from], of: part.of, taken: part.taken, handed: part.handed, key: part.key ?? (part.key === null || part.copy ? null : key) });
        }
      }
    }
  }
  if (links.every((l) => l.taken)) return;
  const scans = [...units.values()].map(({ facts }) => ({ facts }));
  for (const code of topLevelBodies.flat()) scans.push({ facts: scanUnit(code, []), code, isAtOnce: !holdsLater(code) });
  // First as if what a function gives of its argument were a new value: what
  // the function reads and changes is then done to the argument, and that may
  // be to print it, or to change it later. With those names too, only what
  // that finds is added.
  const refused = new Set([...lostNames(links.filter((l) => !l.handed), scans, bundleOf, false), ...lostNames(links, scans, bundleOf, true)]);
  for (const { statement, items } of refused) {
    markUnsupported(statement, "second top-level name for an object that changes");
    for (const module of modules) module.items = module.items.filter((item) => !items.includes(item));
  }
}

/** The values of the second names in `links` that lose a change of their
 * object by the code of `scans`. `isAll`: also one made while the value of a
 * later name is computed. */
function lostNames(links, scans, bundleOf, isAll) {
  const roots = new Map();
  for (const { codes, of, key } of links) {
    for (const code of codes) {
      if (!roots.has(code)) roots.set(code, new Map());
      for (const root of of) roots.get(code).set(root, key);
    }
  }
  // What the root lost has one name, unless another was there before.
  const shared = links.filter((l) => !l.taken);
  links = links.filter((l) => !l.taken || shared.some((s) => [...l.of].some((root) => s.of.has(root) || s.decl === root)));
  const used = new Set();
  // What code changes, `inside` in a member or an element; how deep a
  // method or a function that is given the object goes is not known.
  // `code` is the top-level code that does it, where it does it at once.
  const changes = [];
  const whileComputed = [];
  for (const { facts, code, isAtOnce } of scans) {
    const own = roots.get(code);
    const others = (decls) => new Set([...decls].filter((decl) => !own?.has(decl)));
    for (const decl of others(facts.reads)) used.add(decl);
    const none = new Set();
    changes.push({ changed: others(changesOf(facts, none)), inside: others(changesOf(facts, none)) });
    changes.push({ changed: others(facts.constsMutated), inside: others(facts.constsInside), code: isAtOnce ? code : undefined });
    // Another name may be there while the value of this one is computed
    // (`const best = rows[0]; const all = touch(rows);`).
    if (!isAll || own === undefined) continue;
    const inside = new Set([...facts.constsInside, ...changesOf(facts, none)]);
    // It may change another part than the one it gives: `cols` of
    // `both(data.rows, data.cols)`.
    for (const [root, key] of own) if (inside.has(root) && typeof key === "string" && !readsOnly(code, root, key)) used.add(root);
    if (inside.size > 0 || facts.constsMutated.size > 0) whileComputed.push({ changed: facts.constsMutated, inside, own, code });
  }
  // Names of one object, joined. `data.rows` and `data.cols` are two when
  // nothing uses `data` itself.
  const second = new Set(links.map((l) => l.decl));
  // The sets of roots, each once with every key it is linked by.
  const linked = new Map();
  for (const { of, key } of links) linked.set(of, (linked.get(of) ?? new Set()).add(key));
  const whole = new Set();
  for (const [of, keys] of linked) {
    const isWhole = [...keys].some((key) => typeof key !== "string");
    for (const root of of) if (isWhole || used.has(root) || second.has(root)) whole.add(root);
  }
  const joined = new Map();
  const first = (x) => {
    while (joined.has(x)) x = joined.get(x);
    return x;
  };
  const join = (x, y) => {
    const [a, b] = [first(x), first(y)];
    if (a !== b) joined.set(a, b);
  };
  const parts = new Map();
  /** The one object of all that a link by `key` to one of the set names. */
  const partOf = (of, key) => {
    if (!parts.has(of)) parts.set(of, new Map());
    if (!parts.get(of).has(key)) {
      const [one, ...others] = [...of].map((root) => {
        if (whole.has(root)) return root;
        const single = bundleOf([root]);
        if (single === of) return {};
        return partOf(single, key);
      });
      for (const other of others) join(other, one);
      parts.get(of).set(key, one);
    }
    return parts.get(of).get(key);
  };
  for (const { decl, of, key } of links) join(decl, partOf(of, key));
  const groups = new Map();
  for (const decl of new Set([...second, ...[...linked.keys()].flatMap((of) => [...of])])) {
    if (!groups.has(first(decl))) groups.set(first(decl), { names: new Set(), links: [] });
    groups.get(first(decl)).names.add(decl);
  }
  for (const link of links) groups.get(first(link.decl)).links.push(link);
  // The second names, and what one of them stands for as a whole.
  const named = new Set(second);
  for (const [of, keys] of linked) if (keys.has(undefined)) for (const root of of) named.add(root);
  const refused = new Set();
  for (const { names, links: own } of groups.values()) {
    const inUse = [...names].filter((decl) => used.has(decl));
    if (inUse.length === 0) continue;
    const statements = new Set(own.map(({ value }) => value.statement));
    const above = (code) => code !== undefined && [...statements].every((statement) =>
      statement.getSourceFile() === code.getSourceFile() && code.end <= statement.getStart());
    // Where the name of each link is there from. Found once: a value of the
    // group and all links of it are looked at together below.
    const starts = own.map((link) => {
      const at = ts.findAncestor(link.decl, ts.isVariableDeclaration) ?? link.value.statement;
      return { link, file: at.getSourceFile(), end: at.end };
    });
    // The links by what they are of; many may share one set.
    const madeOf = new Map(own.map((link) => [link.of, []]));
    for (const at of starts) madeOf.get(at.link.of).push(at);
    const all = [...new Set([names, ...madeOf.keys()].flatMap((decls) => [...decls]))];
    const isLost = (inUse.length > 1 && changes.some(({ changed, inside, code }) => !above(code)
      && [...names].some((decl) => inside.has(decl) || (changed.has(decl) && named.has(decl)))))
      || whileComputed.some(({ changed, inside, own: from, code }) => {
        // `data` itself is in no group of `data.rows`.
        const deep = [...inside].some((decl) => names.has(decl)) || own.some((link) => link.codes.includes(code) && [...link.of].some((root) => inside.has(root)));
        if (!deep && ![...changed].some((decl) => names.has(decl))) return false;
        const [file, start] = [code.getSourceFile(), code.getStart()];
        const isThere = (at) => at.file !== file || at.end <= start;
        const before = new Set();
        for (const at of starts) if ((deep || at.link.key === undefined) && isThere(at)) before.add(at.link.decl);
        if (before.size === 0) return false;
        // The names that were there by then have what it was, but for the one
        // that `code` changes it by (`rows` of `const all = grow(rows);`), and
        // so has what is made of them later (`const first = one[0];`).
        const isOnlyName = all.filter((decl) => from.has(decl)).length < 2;
        const stale = new Set(all.filter((decl) => !(isOnlyName && from.has(decl)) && (!second.has(decl) || before.has(decl))));
        for (let size; size !== stale.size;) {
          size = stale.size;
          for (const [of, made] of madeOf) if ([...of].some((root) => stale.has(root))) for (const at of made) if (!isThere(at)) stale.add(at.link.decl);
        }
        return inUse.some((decl) => stale.has(decl));
      });
    if (!isLost) continue;
    for (const { value } of own) refused.add(value);
    for (const of of madeOf.keys()) for (const root of of) constItems.get(root).mutated = true;
  }
  return refused;
}

// A first value that depends on when it is computed (it reads a variable
// the program changes) or does something besides (it prints, reads stdin,
// throws) is computed once, at its place among the top-level statements
// (issue #155), and so is a function that keeps something between its calls
// (issue #239) and a value that holds an object by an interface, which others
// may hold too (issue #157). Any other gives the same value whenever it is
// read.
const timed = (facts) => facts.effects || facts.throws || facts.localTime.length > 0
  || [...facts.reads].some((decl) => constItems.get(decl).mutated);
const callersOf = new Map();
for (const [decl, unit] of units) {
  for (const callee of unit.facts.calls) {
    if (!callersOf.has(callee)) callersOf.set(callee, []);
    callersOf.get(callee).push(decl);
  }
}
/** The units with `is` true of their facts, and those that reach one. */
function reaching(is) {
  const found = new Set([...units].filter(([, unit]) => is(unit.facts)).map(([decl]) => decl));
  for (const decl of found) for (const caller of callersOf.get(decl) ?? []) found.add(caller);
  return found;
}
const calls = (facts, found) => [...facts.calls].some((decl) => found.has(decl));

/** Whether `code` makes a function that keeps something from one call to
 * the next (issue #239): it assigns to a variable of the code around it
 * (`() => ++n`), or uses an object made there (`cache.get(n)`) or changes
 * one given there. Only a function that may run later counts, and what is
 * inside such a function is new at every call. */
function keepsBetweenCalls(code) {
  const outside = (e, fn) => {
    const decl = declarationOf(namedSymbol(e));
    const own = decl && (ts.isVariableDeclaration(decl) || ts.isBindingElement(decl) || ts.isParameter(decl));
    if (!own || ts.findAncestor(decl, (n) => n === fn)) return undefined;
    return ts.findAncestor(decl, ts.isFunctionLike) && decl;
  };
  const keeps = (node, fn) => {
    for (const target of assignedBy(node)) if (rootName(target) && outside(rootName(target), fn)) return true;
    if (ts.isIdentifier(node) && !ts.isPartOfTypeNode(node)) {
      const decl = outside(node, fn);
      const type = decl && checker.getTypeAtLocation(node);
      if (decl && !unchangeable(type) && type.getCallSignatures().length === 0) {
        if (ts.getRootDeclaration(decl).kind !== ts.SyntaxKind.Parameter) return true;
        // What is done with it or a part of it: `log.lines.push(x)`,
        // `groups.get(k)!.push(x)`.
        let e = node;
        for (let p = e.parent; e !== p; p = e.parent) {
          if (ts.isCallExpression(p) && p.expression === e) {
            const callee = resolvedDeclaration(p);
            if (callee === undefined ? MUTATING_METHODS.has(e.name?.text) : units.get(callee).method?.mutates_this) return true;
          } else if (p.expression !== e || ts.isCallExpression(p) || !ts.isExpression(p)) break;
          e = p;
        }
        if (ts.isDeleteExpression(e)) return true;
        if (ts.isVariableDeclaration(e.parent) && !unchangeable(checker.getTypeAtLocation(e))) return true;
        const callee = ts.isCallExpression(e.parent) ? resolvedDeclaration(e.parent) : undefined;
        if (callee !== undefined && changesArgument(callee, e.parent.arguments.indexOf(e))) return true;
      }
    }
    return ts.forEachChild(node, (child) => keeps(child, fn)) ?? false;
  };
  const look = (node) => {
    if (ts.isFunctionLike(node) && !ts.isTypeNode(node)) {
      let e = node;
      while (ts.isParenthesizedExpression(e.parent)) e = e.parent;
      const atOnce = ts.isCallExpression(e.parent) && (e.parent.expression === e || !holdsLater(node));
      if (!atOnce) return keeps(node, node);
    }
    return ts.forEachChild(node, look) ?? false;
  };
  return code.some(look);
}

/** Whether a value of `type` is or holds a function (not a class's
 * methods, which keep nothing but what the object has). */
function holdsFunction(type, seen = new Set()) {
  if (type.isUnionOrIntersection()) return type.types.some((t) => holdsFunction(t, seen));
  if (type.getCallSignatures().length > 0) return true;
  if ((type.flags & ts.TypeFlags.Object) === 0 || seen.has(type) || seen.size > 200) return false;
  seen.add(type);
  const library = isLibFile(type.symbol?.declarations?.[0]?.getSourceFile());
  // `Map<string, F>` holds what its arguments say. `Record<string, F>` and
  // `Readonly<Api>` are the library's too, but have properties or an index.
  if ((library && (type.objectFlags & ts.ObjectFlags.Reference) !== 0) || checker.isTupleType(type)) {
    return checker.getTypeArguments(type).some((t) => holdsFunction(t, seen));
  }
  if (checker.getIndexInfosOfType(type).some((info) => holdsFunction(info.type, seen))) return true;
  return type.getProperties().some((p) => {
    // The methods of a `Date`.
    if (library && p.declarations?.every((d) => isLibFile(d.getSourceFile()))) return false;
    const inClass = p.declarations?.some((d) => ts.isClassLike(d.parent));
    return !(inClass && p.flags & ts.SymbolFlags.Method) && holdsFunction(checker.getTypeOfSymbol(p), seen);
  });
}

const timedUnits = reaching(timed);
let keepingUnits;
/** Whether the first value `value` is or holds a function that keeps
 * something between its calls: read again, it would start over. A value in
 * a cell already (state, a destructuring) is made once anyway. */
function makesKeeping({ code, items, names, facts }) {
  if (items.every((item) => item.mutated || item.pattern)) return false;
  if (!names.some(({ decl }) => holdsFunction(checker.getTypeAtLocation(decl.name)))) return false;
  if (keepingUnits === undefined) {
    for (const unit of units.values()) unit.facts.keeps = keepsBetweenCalls(unit.body);
    keepingUnits = reaching((facts) => facts.keeps);
  }
  return keepsBetweenCalls(code) || calls(facts, keepingUnits);
}
const givenUnits = reaching((facts) => facts.given);
// A function the code does not name (`dispatch(handlers, "list")`) is held
// by a constant, and one holding a function that prints is computed in
// order itself. So a value that runs such a function and reads a constant
// `tied` to one computed in order (it is one, or its first value reads one)
// is computed in order too.
const tied = new Set();
let left = constValues.map((value) => ({ ...value, facts: scanUnit(value.code, []) }));
for (let before = -1; before !== left.length;) {
  before = left.length;
  const reads = (facts) => [...facts.reads].some((decl) => tied.has(decl));
  const readers = reaching(reads);
  left = left.filter((value) => {
    const { facts, items, names } = value;
    value.keeps ??= makesKeeping(value);
    const own = timed(facts) || calls(facts, timedUnits) || value.keeps
      || names.some(({ decl }) => byInterface.holds(checker.getTypeAtLocation(decl.name)));
    if (!own && !reads(facts) && !calls(facts, readers)) return true;
    if (own || facts.given || calls(facts, givenUnits)) for (const item of items) item.in_order = true;
    for (const { decl } of names) tied.add(decl);
    return false;
  });
}

// Local time where the entry point can reach it stops the conversion
// before any model call; in code nothing runs, it is only a note. The
// top-level code of every module is where running starts (a module the
// entry does not import counts too, which only errs toward stopping). A
// call that follows the machine's locale is converted as `en-US`, with a
// note where it runs. A local date is a note too when the program reads no
// `Date` at all (issue #236).
const reached = reachedUnits({
  checker, units, isProjectFile, namedSymbol, targetSymbol, constructionUnit,
  topLevel: topLevelBodies.map((code, i) => ({ code, calls: topLevelFacts[i].calls })),
});
function reachedFrom(pending) {
  const found = new Set();
  while (pending.length > 0) {
    const decl = pending.pop();
    if (found.has(decl) || !units.has(decl)) continue;
    found.add(decl);
    pending.push(...units.get(decl).facts.calls);
  }
  return found;
}
for (const [decl, { facts }] of units) {
  const form = asyncUse(decl);
  if (form !== undefined) facts.asyncUses.push({ node: decl, name: form });
}
// Node tells of a rejected value that is no error in other words than of the
// same value thrown.
if (unhandled) {
  for (const facts of allFacts) for (const node of facts.throwsOther) facts.asyncUses.push({ node, name: "a rejection that is not an Error" });
}
// Asynchronous code counts in every method, whoever calls it, and in what
// `reached` finds besides (the function of a static field).
const mayRun = reachedFrom([...reached, ...[...units.keys()].filter(ts.isClassElement)]);
const asyncUses = [
  ...topLevelFacts.flatMap((facts) => facts.asyncUses.map((use) => ({ ...use, runs: true }))),
  ...[...units.entries()].flatMap(([decl, unit]) => unit.facts.asyncUses.map((use) => ({ ...use, runs: mayRun.has(decl) }))),
];
for (const { node, name, runs } of asyncUses) {
  if (runs) markUnsupported(node, `${ASYNC_OUTSIDE_V1} (${name})`);
  else notes.push(`${relOf(node.getSourceFile())}:${spanOf(node).line}: ${name}: 비동기 코드(v1 범위 밖)이지만 진입점에서 닿지 않는 함수에만 있어 멈추지 않습니다`);
}
if (copied.length > 0) {
  const shown = copied.slice(0, 6).join(", ") + (copied.length > 6 ? ` 외 ${copied.length - 6}개` : "");
  notes.push(`담아 두는 콜백은 함수가 받은 객체의 사본을 담습니다. 뒤에 바뀐 것은 콜백에 보이지 않습니다: ${shown}`);
}
let datesRead;
const isOwnFile = (sf) => inside(sf.fileName, root);
const readsDate = () => (datesRead ??= readsDates({ checker, isOwnFile, fsFunctionName, sources: program.getSourceFiles().filter(isOwnFile) }));
const localUses = [
  ...topLevelFacts.flatMap((facts) => facts.localTime.map((use) => ({ ...use, runs: true }))),
  ...[...units.entries()].flatMap(([decl, unit]) => unit.facts.localTime.map((use) => ({ ...use, runs: reached.has(decl) }))),
];
for (const { node, name, runs, locale, enUs, declared } of localUses) {
  if (enUs) {
    if (runs) notes.push(`${relOf(node.getSourceFile())}:${spanOf(node).line}: ${name}: 로캘을 적지 않아 en-US로 계산합니다. 원본은 컴퓨터의 로캘을 따르므로 다른 로캘에서는 결과가 다를 수 있습니다`);
  } else if (runs && name === LOCAL_DATE && !readsDate()) {
    notes.push(`${relOf(node.getSourceFile())}:${spanOf(node).line}: ${name}: 지역 시각(v1 범위 밖)이지만 프로그램 어디에서도 Date 값을 읽지 않아 멈추지 않습니다. 크레이트에서는 js::Date이고 UTC로만 계산하므로 담긴 시각은 원본과 시간대만큼 다를 수 있습니다`);
  } else if (runs) {
    markUnsupported(node, `${declared ? DECLARED_WITHOUT_VALUE : locale ? LOCALE_OUTSIDE_V1 : LOCAL_TIME_OUTSIDE_V1} (${name})`);
  } else {
    const span = spanOf(node);
    const what = declared ? "선언만 있고 값이 없는 이름" : `${locale ? "로캘·유니코드 데이터 함수" : "지역 시각·현재 시각"}(v1 범위 밖)`;
    notes.push(`${relOf(node.getSourceFile())}:${span.line}: ${name}: ${what}이지만 진입점에서 닿지 않는 함수에만 있어 멈추지 않습니다`);
  }
}

/** Whether the program runs `node`: code outside every function runs by
 * itself, and so does what a class needs to exist. */
function runs(node) {
  for (let at = node; at !== undefined; at = at.parent) {
    if (ts.isAccessor(at) && !units.has(at)) return true;
    if (units.has(at)) return reached.has(at);
    if (ts.isHeritageClause(at) || ts.isDecorator(at) || ts.isClassStaticBlockDeclaration(at)
      || (ts.isPropertyDeclaration(at) && hasModifier(at, ts.SyntaxKind.StaticKeyword))) return true;
  }
  return true;
}
// What only Node can do stops the conversion where the program runs it,
// like local time. Of a package the first use in each file is enough.
const packagesNamed = new Set();
const nodeUses = onlyInNode.findUses();
for (const { node, name, isTest } of nodeUses.uses) {
  const file = relOf(node.getSourceFile());
  const isRun = !isTest && runs(node);
  if (nodeUses.packages.has(name)) {
    const use = `${file} ${name} ${isRun}`;
    if (packagesNamed.has(use)) continue;
    packagesNamed.add(use);
  }
  if (isRun) markUnsupported(node, `${NODE_OUTSIDE_V1} (${name})`);
  else notes.push(`${file}:${spanOf(node).line}: ${name}: Node에서만 되는 것(v1 범위 밖)이지만 ${isTest ? "시험 파일에만" : "진입점에서 닿지 않는 함수에만"} 있어 멈추지 않습니다`);
}
for (const node of nodeUses.messages) {
  notes.push(`${relOf(node.getSourceFile())}:${spanOf(node).line}: error.message || error: 메시지가 빈 오류면 원본은 오류 자체를 씁니다. 그것을 찍으면 스택까지 나오는데 스택은 옮길 수 없어서 그때는 출력이 다릅니다`);
}
for (const { node, answer } of onlyInNode.answers) {
  notes.push(`${relOf(node.getSourceFile())}:${spanOf(node).line}: 이 파일을 직접 실행했는지 묻는 식을 ${answer}로 옮깁니다. 다른 파일이 불러오지 않는 유일한 파일이라 프로그램은 늘 이 파일에서 시작합니다`);
}

/** The enum, or the member of one, that the expression `node` names. */
function enumNamed(node) {
  const at = ts.isPropertyAccessExpression(node) ? node.name
    : ts.isElementAccessExpression(node) && ts.isStringLiteralLike(node.argumentExpression) ? node.argumentExpression : node;
  const symbol = targetSymbol(ts.isShorthandPropertyAssignment(node.parent) && node.parent.name === node
    ? checker.getShorthandAssignmentValueSymbol(node.parent) : checker.getSymbolAtLocation(at));
  return symbol !== undefined && (symbol.flags & (ts.SymbolFlags.Enum | ts.SymbolFlags.EnumMember)) !== 0 ? symbol : undefined;
}

// The prompt of a piece of code shows its own file, so what a member of an
// enum of another file is (`MatchResult.HomeWin` is "H") is said beside it
// (issue #271): the members the code names, and all of them where it takes
// the enum itself (`Object.values(MatchResult)`, `MatchResult[n]`).
const enumValues = new Map();
function readEnumUses(node) {
  if (ts.isTypeNode(node) || ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return;
  const symbol = ts.isIdentifier(node) || ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node)
    ? enumNamed(node) : undefined;
  if (symbol === undefined) {
    ts.forEachChild(node, readEnumUses);
    return;
  }
  const one = (symbol.flags & ts.SymbolFlags.EnumMember) !== 0;
  for (const decl of symbol.declarations ?? []) {
    const from = decl.getSourceFile();
    if (from === node.getSourceFile() || !isProjectFile(from)) continue;
    for (const member of one ? [decl] : decl.members) {
      const value = checker.getConstantValue(member);
      // A computed value is known only when the program runs.
      if (value === undefined) continue;
      const written = one ? node.getText()
        : node.getText() + (ts.isIdentifier(member.name) ? `.${member.name.text}` : `[${member.name.getText()}]`);
      const use = {
        file: relOf(node.getSourceFile()), line: spanOf(node).line, declared: relOf(from),
        enum: (one ? decl.parent : decl).name.text, member: written, value: JSON.stringify(value),
      };
      enumValues.set(JSON.stringify(use), use);
    }
  }
}
for (const sf of program.getSourceFiles()) if (isProjectFile(sf)) readEnumUses(sf);
const enumUses = [...enumValues.values()].sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.line - b.line));
// ------------------------------------------ JSON.parse results with a type

/** Whether no object type of the program can be in `ty`: text, numbers,
 * unknown values, and arrays and records of those. A function is no value
 * JSON gives. */
function holdsNoObject(ty) {
  switch (ty.kind) {
    case "string": case "number": case "boolean": case "literal": case "null": case "undefined": case "void":
    case "any": case "unknown": case "function":
      return true;
    case "object": return ty.fields.length === 0;
    case "other": return ty.text === "object";
    case "array": return holdsNoObject(ty.element);
    case "record": return holdsNoObject(ty.value);
    case "tuple": return ty.elements.every(holdsNoObject);
    case "union": return ty.types.every(holdsNoObject);
    default: return false;
  }
}

/** Where a value whose type the checker does not know gets a declared one:
 * `raw as Todo[]`, `const rows: Row[] = JSON.parse(text)`, `return
 * JSON.parse(text)` in a function that declares its result, an argument, a
 * type guard (`x is Row`), a typed callback called on such a value. Only
 * for a program that uses `JSON.parse`, and only types that may hold an
 * object (issue #189). An `any` or `unknown` value is not followed to the
 * `JSON.parse`: any other one counts too, which only shows the model a rule
 * it does not need. One that a check made `any[]` or `object` is followed
 * (`untypedValues`). `keys_unseen`: no code of the program could show a key
 * the type does not declare (json_shapes.mjs). */
function jsonReads() {
  const sources = files.map((file) => program.getSourceFile(path.join(root, file)));
  if (!sources.some((sf) => sf.text.includes("JSON"))) return [];
  const found = new Map();
  const converted = new Map();
  const unknown = ts.TypeFlags.Any | ts.TypeFlags.Unknown;
  const { isLoose, isUntypedValue, comesFromJson } = untypedValues(ts, checker, sources, isProjectFile);
  isRead = (node) => parses && comesFromJson(node);
  const typeAt = (node) => checker.getTypeAtLocation(node);
  /** `Iterable<any>`: a library type that asks for nothing of the program. */
  const asksNothing = (type) => (type.isUnion() ? type.types.every((t) => (t.flags & ts.TypeFlags.Object) === 0 || asksNothing(t))
    : type.symbol?.declarations?.length > 0 && !isProjectFile(type.symbol.declarations[0].getSourceFile())
      && checker.getTypeArguments(type).every((t) => (t.flags & unknown) !== 0));
  /** What `new Map<string, Todo>(JSON.parse(text))` asks for: an array of
   * what the `Iterable` gives. */
  const itemsAsked = (type) => {
    const asked = checker.getNonNullableType(type);
    const isIterable = asked.symbol?.name === "Iterable" && isLibFile(asked.symbol.declarations?.[0]?.getSourceFile());
    return isIterable ? { kind: "array", element: convert(checker.getTypeArguments(asked)[0]) } : undefined;
  };
  const add = (node, ty, type) => {
    if (holdsNoObject(ty)) return;
    const read = { file: relOf(node.getSourceFile()), line: spanOf(node).line, ty };
    const key = JSON.stringify(read);
    if (!found.has(key)) found.set(key, { read, types: [] });
    found.get(key).types.push(type);
  };
  const declared = (typeNode) => [convertNode(typeNode), checker.getTypeFromTypeNode(typeNode)];
  const visit = (node) => {
    if (!parses && ts.isExpression(node) && isJsonParse(node)) parses = true;
    if (ts.isAsExpression(node) && !ts.isConstTypeReference(node.type)) {
      if (isUntypedValue(node.expression)) add(node, ...declared(node.type));
    } else if (ts.isTypePredicateNode(node) && node.type && ts.isIdentifier(node.parameterName)) {
      if (isUntypedValue(node.parameterName)) add(node, ...declared(node.type));
    } else if (ts.isCallExpression(node)) {
      // `raw.map((todo: Todo) => ..)`, `raw.map(titleOf)`
      const callee = node.expression;
      const owner = ts.isPropertyAccessExpression(callee) ? callee.expression : callee;
      for (const arg of node.arguments) {
        const own = typeAt(arg).getCallSignatures()[0]?.declaration;
        if (!own?.parameters || !isProjectFile(own.getSourceFile()) || !isUntypedValue(owner)) continue;
        for (const param of own.parameters) if (param.type) add(arg, ...declared(param.type));
      }
      // `Object.assign(config, JSON.parse(text))`: `config` gets the keys. A
      // literal there is a new object, of the type of the call.
      const { name, args: [target, ...others] } = libraryCall(node);
      if (name === "Object.assign" && target !== undefined && !ts.isObjectLiteralExpression(bare(target))) {
        for (const arg of others) if (isUntypedValue(arg)) add(arg, convert(typeAt(target)), typeAt(target));
      }
    }
    const isAny = ts.isExpression(node) && (typeAt(node).flags & ts.TypeFlags.Any) !== 0;
    if (isAny || (ts.isExpression(node) && !ts.isSpreadElement(node) && isLoose(typeAt(node)))) {
      const type = checker.getContextualType(node);
      if (type && (type.flags & unknown) === 0 && (isAny || (!isLoose(type) && !asksNothing(type) && isUntypedValue(node)))) {
        if (!converted.has(type)) converted.set(type, itemsAsked(type) ?? convert(type));
        const ty = converted.get(type);
        // A generic function called with the value takes anything.
        const passed = ts.isCallOrNewExpression(node.parent) && node.parent.expression !== node;
        if (!(passed && ty.kind === "type_param")) add(node, ty, type);
      }
    }
    ts.forEachChild(node, visit);
  };
  for (const sf of sources) visit(sf);
  if (!parses || found.size === 0) return [];
  const isShown = keysShown();
  return [...found.values()].map(({ read, types }) => (types.some((t) => isShown(t)) ? read : { ...read, keys_unseen: true }));
}

let parses = false; // whether the program calls JSON.parse
let isRead = () => false; // whether an expression may give a value it read, set by `jsonReads`
let shown;
const sourceFiles = () => files.map((file) => program.getSourceFile(path.join(root, file)));
const keysShown = () => (shown ??= shownShapes(ts, checker, sourceFiles(), isProjectFile));

/** Puts the fields of the object types whose keys can be seen in the order
 * in which the program makes such objects (issue #224). It runs last: what
 * it asks the checker would change the order of the members of unions. */
function orderFields() {
  const seen = layouts.filter(({ type }) => keysShown()(type, false));
  if (seen.length === 0) return;
  const inOrder = createdOrder(ts, checker, sourceFiles(), isProjectFile, isRead);
  const place = (node) => `${relOf(node.getSourceFile())}:${spanOf(node).line}`;
  // They were found in an order that follows what the checker was asked before.
  const fileOf = (node) => files.indexOf(relOf(node.getSourceFile()));
  const inSource = (nodes) => [...nodes].sort((a, b) => fileOf(a) - fileOf(b) || a.pos - b.pos);
  const said = new Map();
  for (const { type, fields } of seen) {
    const names = fields.map((f) => f.name);
    const { keys, places, node, made, tag } = inOrder(type, names);
    if (keys && keys !== names) fields.sort((a, b) => keys.indexOf(a.name) - keys.indexOf(b.name));
    // The Rust enum of a union writes the field that tells its members apart first.
    const tagLater = tag !== undefined && (keys ?? names)[0] !== tag;
    if (!places && !tagLater) continue;
    said.set(node, places
      ? `객체의 키 순서가 하나로 정해지지 않아(${[...new Set(inSource(places).map(place))].join(", ")}) 선언 순서로 둡니다`
      : `유니언을 가르는 필드를 맨 앞에 쓰지만 원본은 다른 자리에 넣습니다(${tag}, ${place(made)})`);
  }
  for (const [node, why] of said) {
    const named = ts.isInterfaceDeclaration(node) ? node : ts.isTypeAliasDeclaration(node.parent) ? node.parent : undefined;
    notes.push(`${place(node)}: ${named?.name.text ?? "이름 없는 타입"}: ${why}. JSON과 console.log에 나오는 키 순서가 원본과 다를 수 있습니다`);
  }
}
const reads = jsonReads();
orderFields();

// The uses of classes that go another way, as local time.
const running = new Set([...topLevelFacts, ...[...reached].map((decl) => units.get(decl).facts)]);
// The static methods that run with `this` a class below their own.
const belowOwn = new Set([...running].flatMap((facts) => [...facts.subclassCalls]));
for (const decl of belowOwn) for (const callee of units.get(decl).facts.thisCallees) belowOwn.add(callee);
// The code that reports an error reads its fields, so naming the class, or
// one below it, is enough for a getter.
const named = new Set([...running].flatMap((facts) => [...facts.classes]));
for (const cls of named) if (parentClass(cls) !== undefined) named.add(parentClass(cls));
/** The functions that use `this` and are no members of a class: methods and
 * accessors of object literals, `function` declarations and expressions
 * (issue #297). `this` is the object they are called on, and in Rust a
 * function in a field cannot reach the others. An arrow function has the
 * `this` around it. */
function functionsWithThis() {
  const found = new Set();
  const visit = (node) => {
    if (node.kind === ts.SyntaxKind.ThisKeyword) {
      const home = ts.findAncestor(node.parent, (at) => ts.isClassLike(at) || (ts.isFunctionLike(at) && !ts.isArrowFunction(at)));
      if (home !== undefined && !ts.isClassLike(home) && !ts.isClassLike(home.parent)) found.add(home);
    }
    ts.forEachChild(node, visit);
  };
  program.getSourceFiles().filter(isProjectFile).forEach(visit);
  return [...found];
}
const classUses = [
  ...functionsWithThis().map((node) => {
    // A method may be called through an interface: its class is enough.
    const unit = ts.findAncestor(node, (at) => units.has(at));
    return {
      node, why: "this in a function that is no class member", what: "클래스의 멤버가 아닌 함수가 this를 쓰는 코드",
      runs: unit === undefined || reached.has(unit) || named.has(ts.findAncestor(unit, ts.isClassLike)),
    };
  }),
  ...allFacts.flatMap((facts) => facts.staticSets.map(({ node, below }) => ({
    node, why: "a static field assigned through a subclass", what: "상속한 클래스로 정적 필드에 대입하는 코드",
    runs: running.has(facts) && (below || ts.findAncestor(node, (n) => belowOwn.has(n)) !== undefined),
  }))),
  ...errorGetters.map((node) => ({
    node, why: "a getter for the name or message of an error", what: "오류 클래스의 name이나 message를 정하는 getter",
    runs: named.has(node.parent),
  })),
  ...genericErrors.map((node) => ({
    node, why: "an error class with type parameters", what: "타입 매개변수가 있는 오류 클래스",
    runs: named.has(node),
  })),
];
for (const { node, why, what, runs } of classUses) {
  if (runs) markUnsupported(node, `${CLASS_USE_OUTSIDE_V1} (${why})`);
  else notes.push(`${relOf(node.getSourceFile())}:${spanOf(node).line}: ${what}(v1 범위 밖)이지만 진입점에서 그렇게 쓰는 곳을 찾지 못해 멈추지 않습니다`);
}

/** An object that two places hold, one of which changes it before the other
 * is used (issue #272), read like local time: in Rust each has its own.
 * `SHARED_OUTSIDE_V1 (<the object> is also <the other place>)`. */
const SHARED_OUTSIDE_V1 = "shared object outside the v1 range";
const shared = sharedObjects({
  checker, sources: files.map((file) => program.getSourceFile(path.join(root, file))), units, constItems, handedOut: handedOutBy,
  topLevelOf: partsOf, targetSymbol, unchangeable, isObject: (type) => byInterface.isObject(type), runs, order, found: callbacks.found,
});
/** `Service.store` for a member, `store` for a variable or a member of a type
 * without a name. */
function placeName(symbol) {
  const at = symbol.valueDeclaration; // none for a member of a mapped type
  const holder = at && ts.isParameter(at) ? at.parent.parent : at?.parent;
  return shortened(at === undefined || ts.isVariableDeclaration(at) || holder.name?.text === undefined ? symbol.name : `${holder.name.text}${memberText(symbol.name)}`);
}
for (const { node, name, field, isRun, isAny } of shared) {
  if (field === undefined && !isAny) callbacks.stopsAt(node, name);
  else if (isRun) markUnsupported(node, `${SHARED_OUTSIDE_V1} (${excerptOf(name)} ${isAny ? "is one of too many objects" : `is also ${placeName(field)}`})`);
  else notes.push(`${relOf(node.getSourceFile())}:${spanOf(node).line}: ${excerptOf(name)}: 두 곳에 담겨 바뀌는 객체(v1 범위 밖)이지만 진입점에서 닿지 않는 함수에만 있어 멈추지 않습니다`);
}

/** Where the program prints more than one text (issue #268), and the shapes
 * of the values. */
const prints = nodeUses.prints.map(({ node, shapes }) => ({ file: relOf(node.getSourceFile()), line: spanOf(node).line, shapes }));

unsupported.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.line - b.line || a.column - b.column));
const out = {
  schema_version: SCHEMA_VERSION,
  lang: "typescript",
  frontend: `typescript ${ts.version}`,
  modules,
  unsupported,
  ...(notes.length > 0 ? { notes } : {}),
  ...(enumUses.length > 0 ? { enum_values: enumUses } : {}),
  ...(waits.size > 0 ? { waits: [...waits.values()].sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.line - b.line)) } : {}),
  ...(reads.length > 0 ? { json_reads: reads } : {}),
  ...(changedCopies.length > 0 ? { copy_changes: changedCopies } : {}),
  ...(prints.length > 0 ? { prints } : {}),
};
process.stdout.write(JSON.stringify(out) + "\n");
