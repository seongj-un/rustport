// What the converted program cannot do as Node does (issue #267): values
// that differ on every run, timers and other code that runs later, other
// processes and the network, code made while it runs, npm packages, the
// place of the program's own files, an error printed whole (its stack
// names files and lines of the original), the ways of `console` to print
// that the runtime does not have (issue #268), and built-in functions the
// program replaces (issue #229, `replaced.mjs`).
//
// Names count where they are mentioned, not only where they are called, so
// `const id = randomUUID` and `rows.sort(() => Math.random())` count too.

import { isBuiltin } from "node:module";
import ts from "typescript";

import { errorValues } from "./error_values.mjs";
import { printedShapes, STOPS } from "./print_values.mjs";
import { replacedFunctions } from "./replaced.mjs";
import { bare, isAccess, keyOf, wrapped } from "./syntax.mjs";

/** Modules of Node of which nothing can be converted; `x/promises` is also
 * the member `promises` of `x`. */
const MODULES = new Set([
  "child_process", "cluster", "worker_threads", "http", "http2", "https", "net", "dgram", "dns", "dns/promises", "tls",
  "inspector", "repl", "vm", "v8", "perf_hooks", "timers", "timers/promises", "sqlite", "wasi",
  "path/win32",
]);
/** Members of other modules and of global objects. */
const MEMBERS = {
  crypto: new Set([
    "randomUUID", "randomBytes", "randomInt", "randomFill", "randomFillSync", "getRandomValues", "webcrypto",
    "generateKey", "generateKeySync", "generateKeyPair", "generateKeyPairSync",
  ]),
  os: new Set([
    "availableParallelism", "cpus", "freemem", "hostname", "loadavg", "machine", "networkInterfaces", "release",
    "totalmem", "uptime", "userInfo", "version",
  ]),
  path: new Set(["win32", "matchesGlob", "toNamespacedPath"]),
  // `chdir`: the runtime opens files in the folder the program started in.
  process: new Set([
    "hrtime", "uptime", "memoryUsage", "cpuUsage", "resourceUsage", "pid", "ppid", "version", "versions", "execPath",
    "nextTick", "kill", "abort", "chdir",
  ]),
  // These give what they read to a function that runs later. The ones that
  // write are stops of their own (`file operation outside the v1 range`).
  fs: new Set([
    "readFile", "readdir", "readlink", "realpath", "stat", "lstat", "access", "exists", "opendir", "createReadStream", "watch", "watchFile",
  ]),
  Math: new Set(["random"]),
  console: new Set([
    "time", "timeEnd", "timeLog", "trace", "assert", "count", "countReset", "dir", "dirxml", "group", "groupCollapsed", "groupEnd", "table",
  ]),
  util: new Set(["inspect", "format", "formatWithOptions"]),
};
const GLOBAL_OBJECTS = new Set(["crypto", "process", "Math", "console", "globalThis", "global"]);
/** Objects that may not go where they cannot be followed (`f(Math)`). */
const NOT_PASSED = new Set(["crypto", "os", "process", "Math", "globalThis"]);
const GLOBALS = new Set([
  "setTimeout", "setInterval", "setImmediate", "queueMicrotask", "fetch", "WebSocket", "performance", "__dirname", "__filename", "eval",
]);
/** Of `process.stdin`: `readFileSync(process.stdin.fd)` is converted, and
 * so is `readline.createInterface({ input: process.stdin })`, but not what
 * comes in pieces at its own time (`process.stdin.on("data", ..)`). */
const STDIN = new Set(["fd", "isTTY"]);
const PRINTS = new Set(["log", "error", "warn", "info", "debug"]);
const EQUAL = new Set([ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.EqualsEqualsToken]);
const UNEQUAL = new Set([ts.SyntaxKind.ExclamationEqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsToken]);
/** How many names set to one another are followed. */
const MAX_NAMES = 8;
/** How long the shapes that one function prints may be together: its prompt
 * says them all. */
const MAX_SAID = 20_000;
const TEST_FILE = /(^|\/)(__tests__|__mocks__|tests?)\/|\.(test|spec)\.ts$|(^|\/)(jest|vitest)\.config\.ts$/;

const plain = (name) => name.replace(/^node:/, "").replace(/^path\/posix$/, "path");
/** Whether `name` is neither a file of the program nor a module of Node,
 * which may be written without `node:`. */
export const isPackage = (name) => !name.startsWith(".") && !name.startsWith("node:") && !isBuiltin(name);

/** The module `import x = require("name")` names. */
export const requiredBy = (node) => (ts.isImportEqualsDeclaration(node) && ts.isExternalModuleReference(node.moduleReference)
  && ts.isStringLiteral(node.moduleReference.expression) ? node.moduleReference.expression : undefined);

const isImportMeta = (node) => ts.isMetaProperty(node) && node.keywordToken === ts.SyntaxKind.ImportKeyword;

/** What the files `sources` of the program use of the above, as
 * `{ node, name, isTest }`, and the questions "was this file started
 * directly?" whose answer is certain, as `{ node, answer }`. `packages`
 * are the names in `uses` that are npm packages, `messages` every
 * `error.message || error`. `prints` are the calls of `console.log` that
 * print more than one text, as `{ node, shapes }`. */
export function nodeOnly({ checker, sources, isProjectFile, relOf }) {
  /** The other files each file imports. */
  const imports = new Map(sources.map((source) => {
    const found = new Set();
    const visit = (node) => {
      const from = ts.isImportDeclaration(node) || ts.isExportDeclaration(node) ? node.moduleSpecifier
        : requiredBy(node) ?? (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword ? node.arguments[0] : undefined);
      for (const d of (from && checker.getSymbolAtLocation(from)?.declarations) ?? []) {
        if (ts.isSourceFile(d) && d !== source) found.add(d);
      }
      ts.forEachChild(node, visit);
    };
    visit(source);
    return [source, found];
  }));
  // A test file is part of the program only where the program imports it.
  const program = new Set(sources.filter((source) => !TEST_FILE.test(relOf(source))));
  for (const source of program) for (const other of imports.get(source) ?? []) program.add(other);
  const starts = [...program].filter((source) => ![...program].some((other) => imports.get(other)?.has(source)));
  /** The file the program starts from: the only one no other imports. */
  const startFile = starts.length === 1 ? starts[0] : undefined;

  const inProgram = (d) => isProjectFile(d.getSourceFile()) && (ts.getCombinedModifierFlags(d) & ts.ModifierFlags.Ambient) === 0;
  const symbolOf = (id) => (ts.isShorthandPropertyAssignment(id.parent) && id.parent.name === id
    ? checker.getShorthandAssignmentValueSymbol(id.parent) : checker.getSymbolAtLocation(id));
  const isGlobal = (e, name) => ts.isIdentifier(e) && e.text === name && !symbolOf(e)?.declarations?.some(inProgram);
  const isRequire = (e) => ts.isCallExpression(e) && e.arguments.length > 0 && isGlobal(e.expression, "require");

  /** The module `id` is imported from and its name there (`*` for the
   * module itself), also through files of the program that pass it on. */
  const importedAs = (id) => {
    let symbol = symbolOf(id);
    for (let i = 0; symbol !== undefined && i < MAX_NAMES; i++) {
      for (const d of symbol.declarations ?? []) {
        const from = requiredBy(d)
          ?? ts.findAncestor(d, (n) => ts.isImportDeclaration(n) || ts.isExportDeclaration(n))?.moduleSpecifier;
        if (from === undefined || !ts.isStringLiteral(from) || from.text.startsWith(".")) continue;
        const name = ts.isImportSpecifier(d) || ts.isExportSpecifier(d) ? (d.propertyName ?? d.name).text : "default";
        return { from: from.text, name: name === "default" ? "*" : name };
      }
      if ((symbol.flags & ts.SymbolFlags.Alias) === 0) return undefined;
      symbol = checker.getImmediateAliasedSymbol(symbol);
    }
    return undefined;
  };
  /** The object that is the member `key` of `object`. */
  const memberObject = (object, key) => {
    if (object === "globalThis") return GLOBAL_OBJECTS.has(key) ? key : undefined;
    if (object === "path" && key === "posix") return "path";
    return object === "process" && key === "stdin" ? "process.stdin" : undefined;
  };
  /** The object a pattern takes the name `element` from. */
  const patternObject = (element, names) => {
    const { parent } = element.parent;
    if (ts.isVariableDeclaration(parent)) return parent.initializer && objectOf(parent.initializer, names + 1);
    return ts.isBindingElement(parent) ? memberObject(patternObject(parent, names + 1), nameIn(parent)) : undefined;
  };
  const nameIn = (element) => {
    const name = element.propertyName ?? element.name;
    return element.dotDotDotToken === undefined && (ts.isIdentifier(name) || ts.isStringLiteral(name)) ? name.text : undefined;
  };
  /** The module or the global object that `e` is: `Math`, `os` of `import
   * os from "os"`, `require("os")`, `process.stdin`, or a name set to one
   * of these. */
  const objectOf = (e, names = 0) => {
    e = bare(e);
    if (names > MAX_NAMES) return undefined;
    if (isRequire(e)) return ts.isStringLiteralLike(e.arguments[0]) ? plain(e.arguments[0].text) : undefined;
    if (isAccess(e)) return memberObject(objectOf(e.expression, names + 1), keyOf(e));
    if (!ts.isIdentifier(e)) return undefined;
    if (GLOBAL_OBJECTS.has(e.text) && isGlobal(e, e.text)) return e.text === "global" ? "globalThis" : e.text;
    const imported = importedAs(e);
    if (imported !== undefined) return imported.name === "*" ? plain(imported.from) : memberObject(plain(imported.from), imported.name);
    const decl = symbolOf(e)?.valueDeclaration;
    if (decl === undefined) return undefined;
    if (ts.isBindingElement(decl)) return ts.isObjectBindingPattern(decl.parent) ? memberObject(patternObject(decl, names), nameIn(decl)) : undefined;
    return ts.isVariableDeclaration(decl) && decl.initializer !== undefined ? objectOf(decl.initializer, names + 1) : undefined;
  };
  /** Whether `objectOf` follows `e` from here, or nothing is done with it. */
  const isFollowed = (e, object) => {
    const outer = wrapped(e);
    const p = outer.parent;
    if ((isAccess(p) && p.expression === outer) || (ts.isVariableDeclaration(p) && p.initializer === outer)) return true;
    if (ts.isTypeOfExpression(p) || ts.isExpressionStatement(p)) return true;
    // `createInterface({ input: process.stdin })`; `for await` is left to
    // the rules for `await`.
    return object === "process.stdin" && ((ts.isForOfStatement(p) && p.expression === outer) || p.name?.text === "input"
      || (ts.isCallExpression(p) && calledOf(p, "readline") === "createInterface"));
  };
  /** The function of Node's module `module` that `call` calls. */
  const calledOf = (call, module) => {
    const callee = bare(call.expression);
    if (isAccess(callee)) return objectOf(callee.expression) === module ? keyOf(callee) : undefined;
    const from = ts.isIdentifier(callee) ? importedAs(callee) : undefined;
    return from !== undefined && plain(from.from) === module ? from.name : undefined;
  };
  /** The member of a module or of a global object that `e` is
   * (`path.join`); `STOPS` for a part of what stops the conversion. */
  const memberOf = (e) => {
    e = bare(e);
    const named = (object, name) => (object === undefined ? undefined
      : (!GLOBAL_OBJECTS.has(object) && object !== "process.stdin" && isPackage(object)) || MODULES.has(object) || memberUse(object, name) !== undefined
        ? STOPS : `${object}.${name}`);
    if (isAccess(e)) return named(objectOf(e.expression), keyOf(e)) ?? (memberOf(e.expression) === STOPS ? STOPS : undefined);
    if (ts.isMetaProperty(e)) return STOPS;
    // `new Function("return 1")()`
    if (ts.isCallOrNewExpression(e)) return memberOf(e.expression) === STOPS ? STOPS : undefined;
    if (!ts.isIdentifier(e)) return undefined;
    if ((GLOBALS.has(e.text) || e.text === "Function") && isGlobal(e, e.text)) return STOPS;
    const from = importedAs(e);
    if (from !== undefined) return named(plain(from.from), from.name);
    const decl = symbolOf(e)?.valueDeclaration;
    return decl !== undefined && ts.isBindingElement(decl) && ts.isObjectBindingPattern(decl.parent) ? named(patternObject(decl, 0), nameIn(decl)) : undefined;
  };

  /** `e` in `createInterface({ input: e })`. */
  const isLineInput = (e) => {
    const p = wrapped(e).parent;
    const call = ts.isObjectLiteralElementLike(p) && p.name?.text === "input" ? p.parent.parent : undefined;
    return call !== undefined && ts.isCallExpression(call) && calledOf(call, "readline") === "createInterface";
  };
  /** Whether the stream that the call `opened` gives, or the name set to it,
   * stands nowhere else. Other files are not looked at. */
  const isReadByLine = (opened) => {
    const outer = wrapped(opened);
    const p = outer.parent;
    if (!ts.isVariableDeclaration(p) || p.initializer !== outer || !ts.isIdentifier(p.name)) return isLineInput(opened);
    if ((ts.getCombinedModifierFlags(p) & ts.ModifierFlags.Export) !== 0) return false;
    const symbol = symbolOf(p.name);
    const isOther = (node) => (ts.isIdentifier(node) && node !== p.name && node.text === p.name.text
      && (symbolOf(node) === symbol || ts.isExportSpecifier(node.parent)) && !isLineInput(node))
      || ts.forEachChild(node, isOther) === true;
    return !isOther(p.getSourceFile());
  };

  const replacedBy = replacedFunctions({ checker, isProjectFile, symbolOf, isGlobal, objectOf });
  const { follow, isError, isOneError, isHanded, isHeld, isOnlyError, isMessageFirst } = errorValues({ checker, sources: [...program], inProgram, symbolOf });
  const { shapesOf, isText } = printedShapes({ checker, sources: [...program], inProgram, symbolOf, isOnlyError, isMessageFirst, memberOf });
  /** The function of `console` that `e` is: `console.error`, a name set to
   * it, `console.error.bind(console)`. */
  const printOf = (e, names = 0) => {
    e = bare(e);
    if (names > MAX_NAMES) return undefined;
    if (ts.isCallExpression(e)) {
      const callee = bare(e.expression);
      return isAccess(callee) && keyOf(callee) === "bind" ? printOf(callee.expression, names + 1) : undefined;
    }
    if (isAccess(e)) return PRINTS.has(keyOf(e)) && objectOf(e.expression) === "console" ? keyOf(e) : undefined;
    const decl = ts.isIdentifier(e) ? symbolOf(e)?.valueDeclaration : undefined;
    if (decl === undefined) return undefined;
    if (ts.isBindingElement(decl)) return PRINTS.has(nameIn(decl)) && patternObject(decl, 0) === "console" ? nameIn(decl) : undefined;
    return ts.isVariableDeclaration(decl) && decl.initializer !== undefined ? printOf(decl.initializer, names + 1) : undefined;
  };

  /** Whether `e`, `console` or a function of it given to something else,
   * is asked there only to print one text. */
  const printsOneText = (e) => {
    const asked = checker.getContextualType(wrapped(e));
    if (asked === undefined || (asked.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown)) !== 0) return false;
    const functions = printOf(e) !== undefined ? [asked]
      : checker.getPropertiesOfType(asked).filter((p) => PRINTS.has(p.name)).map((p) => checker.getTypeOfSymbol(p));
    return functions.every((type) => {
      const [signature] = checker.getNonNullableType(type).getCallSignatures();
      return signature?.parameters.length === 1 && isText(checker.getTypeOfSymbol(signature.parameters[0]));
    });
  };
  const prints = [];
  const said = new Map(); // an outermost function or a file -> what it prints
  /** Whether the prompt of the function around `node` can still say these
   * shapes, each of them once. */
  const isSayable = (node, shapes) => {
    let holder = node.getSourceFile();
    for (let up = node.parent; up !== undefined; up = up.parent) if (ts.isFunctionLike(up)) holder = up;
    if (!said.has(holder)) said.set(holder, { parts: new Set(), length: 0 });
    const all = said.get(holder);
    for (const part of shapes.flatMap(({ text, shape }) => [`=${text}`, `:${shape}`])) {
      if (!all.parts.has(part)) all.length += part.length;
      all.parts.add(part);
    }
    return all.length <= MAX_SAID;
  };

  const packages = new Set();
  /** Whether nothing of the module `name` can be converted. */
  const isOutside = (name) => {
    if (isPackage(name)) packages.add(name);
    return packages.has(name) || MODULES.has(plain(name));
  };
  /** The use a member of a module or of a global object is, if any. */
  const memberUse = (object, name) => {
    if (object === "process.stdin") return STDIN.has(name) ? undefined : object;
    if (object === "globalThis" && (GLOBALS.has(name) || name === "Function")) return name;
    if (name === undefined) return Object.hasOwn(MEMBERS, object ?? "") || object === "globalThis" ? `${object}[..]` : undefined;
    if (name === "promises" && MODULES.has(`${object}/promises`)) return `${object}/promises`;
    return Object.hasOwn(MEMBERS, object ?? "") && MEMBERS[object].has(name) ? `${object}.${name}` : undefined;
  };

  /** The call whose function `node` is. */
  const callAt = (node) => {
    const { parent } = wrapped(node);
    return (ts.isCallExpression(parent) || ts.isNewExpression(parent)) && bare(parent.expression) === node ? parent : undefined;
  };
  /** What `node` itself uses that cannot be converted. */
  const useAt = (node) => {
    const name = nameAt(node);
    return name === "fs.createReadStream" && callAt(node) !== undefined && isReadByLine(callAt(node)) ? undefined : name;
  };
  const nameAt = (node) => {
    if (isImportMeta(node)) return "import.meta";
    if (ts.isCallExpression(node)) {
      const how = node.expression.kind === ts.SyntaxKind.ImportKeyword ? "import" : isRequire(node) ? "require" : undefined;
      if (how !== undefined) {
        const from = ts.isStringLiteralLike(node.arguments[0]) ? node.arguments[0].text : undefined;
        if (from !== undefined && isOutside(from)) return from;
        // `await import("./add.ts")` and `require("fs")` are followed.
        return from !== undefined && from.startsWith(".") === (how === "import") ? undefined : `${how}(..)`;
      }
      const print = printOf(node.expression);
      if (print !== undefined) {
        const [first, ...others] = node.arguments;
        if (node.arguments.some(isError)) return `console.${print}(error)`;
        const { shapes, why } = shapesOf([...node.arguments]);
        if (why !== undefined) return `console.${print} of ${why}`;
        if (!isSayable(node, shapes)) return `console.${print} of more values than a prompt can say`;
        const only = first !== undefined && isMessageFirst(bare(first)) ? bare(first).left : first;
        if (others.length > 0 || (only !== undefined && (ts.isSpreadElement(only) || !isText(checker.getTypeAtLocation(only))))) prints.push({ node, shapes });
      }
    }
    // `main().catch(console.error)`, `errors.forEach(console.error)`
    if (node.parent !== undefined && ts.isCallExpression(node.parent) && node.parent.expression !== node && printOf(node) !== undefined) {
      const callee = bare(node.parent.expression);
      if (isHanded(node.parent, node) || (isAccess(callee) && keyOf(callee) === "forEach" && isError(callee.expression))) return `console.${printOf(node)}(error)`;
      if (ts.isExpression(node) && !printsOneText(node)) return `console.${printOf(node)} as a value`;
    }
    if (isAccess(node) || ts.isIdentifier(node)) {
      const p = node.parent;
      const isName = ts.isIdentifier(node) && ((p.name === node && !ts.isShorthandPropertyAssignment(p)) || p.propertyName === node);
      const object = isName ? undefined : objectOf(node);
      if ((NOT_PASSED.has(object) || object === "process.stdin") && !isFollowed(node, object)) return object === "process.stdin" ? object : `${object} as a value`;
    }
    if (isAccess(node)) {
      if (keyOf(node) === "stack" && isOneError(node.expression)) return "Error.stack";
      if (keyOf(node) === "main" && isGlobal(bare(node.expression), "require")) return "require.main";
      return memberUse(objectOf(node.expression), keyOf(node));
    }
    // `const { random } = Math`, `const { stack } = error`
    if (ts.isBindingElement(node) && ts.isObjectBindingPattern(node.parent)) {
      const { parent } = node.parent;
      if (nameIn(node) === "stack" && (isHeld(parent) || (parent.initializer !== undefined && isOneError(parent.initializer))
        || (ts.isParameter(parent) && isOneError(parent)))) return "Error.stack";
      const object = patternObject(node, 0);
      return ts.isObjectBindingPattern(node.name) || ts.isArrayBindingPattern(node.name) || memberObject(object, nameIn(node)) !== undefined
        ? undefined : memberUse(object, nameIn(node));
    }
    const p = node.parent;
    if (!ts.isIdentifier(node) || (p.name === node && !ts.isShorthandPropertyAssignment(p)) || p.propertyName === node) return undefined;
    if (GLOBALS.has(node.text) && isGlobal(node, node.text)) return node.text;
    if (node.text === "Function" && isGlobal(node, "Function")) {
      const outer = wrapped(node);
      const isAsked = ts.isBinaryExpression(outer.parent) && outer.parent.right === outer && outer.parent.operatorToken.kind === ts.SyntaxKind.InstanceOfKeyword;
      return isAsked ? undefined : "Function";
    }
    const from = importedAs(node);
    if (from === undefined) return undefined;
    const module = plain(from.from);
    if (isOutside(from.from)) return packages.has(from.from) ? from.from : from.name === "*" ? module : `${module}.${from.name}`;
    return from.name === "*" || memberObject(module, from.name) !== undefined ? undefined : memberUse(module, from.name);
  };

  /** What a side of "was this file started directly?" is: the file itself
   * or the script Node was given, as a path or as a `file:` URL. */
  const sideOf = (e) => {
    e = bare(e);
    const asUrl = (side) => (side?.endsWith("path") ? side.replace("path", "url") : undefined);
    if (isGlobal(e, "__filename")) return "file path";
    if (isAccess(e)) {
      const held = bare(e.expression);
      const key = keyOf(e);
      if (isImportMeta(held)) return key === "url" ? "file url" : key === "filename" ? "file path" : undefined;
      if (key === "1" && isAccess(held) && keyOf(held) === "argv" && objectOf(held.expression) === "process") return "script path";
      return key === "href" && ts.isCallExpression(held) && calledOf(held, "url") === "pathToFileURL" ? asUrl(sideOf(held.arguments[0])) : undefined;
    }
    if (ts.isTemplateExpression(e)) {
      return e.head.text === "file://" && e.templateSpans.length === 1 && e.templateSpans[0].literal.text === ""
        ? asUrl(sideOf(e.templateSpans[0].expression)) : undefined;
    }
    if (!ts.isCallExpression(e) || e.arguments.length !== 1) return undefined;
    if (calledOf(e, "url") === "fileURLToPath") return sideOf(e.arguments[0]) === "file url" ? "file path" : undefined;
    if (calledOf(e, "path") !== "resolve") return undefined;
    const side = sideOf(e.arguments[0]);
    return side?.endsWith("path") ? side : undefined;
  };
  /** The answer to `node` when it is that question: yes in the file the
   * program starts from. `undefined` when it is not certain. */
  const startedDirectly = (node) => {
    let yes;
    if (isAccess(node) && keyOf(node) === "main" && isImportMeta(bare(node.expression))) yes = true;
    if (ts.isBinaryExpression(node) && (EQUAL.has(node.operatorToken.kind) || UNEQUAL.has(node.operatorToken.kind))) {
      const sides = [bare(node.left), bare(node.right)];
      const isMain = (a, b) => isAccess(a) && keyOf(a) === "main" && isGlobal(a.expression, "require") && isGlobal(b, "module");
      if (["file path,script path", "file url,script url"].includes(sides.map(sideOf).sort().join())
        || isMain(...sides) || isMain(...sides.toReversed())) yes = EQUAL.has(node.operatorToken.kind);
    }
    return node.getSourceFile() === startFile ? yes : undefined;
  };

  /** Whether `node` makes no value: a type. `extends Base` makes one. */
  const isType = (node) => (ts.isTypeNode(node) && !ts.isExpressionWithTypeArguments(node)) || ts.isInterfaceDeclaration(node)
    || ts.isTypeAliasDeclaration(node) || (ts.isHeritageClause(node) && node.token === ts.SyntaxKind.ImplementsKeyword);
  const answers = [];
  const findAnswers = (node) => {
    if (isType(node) || requiredBy(node) || ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return;
    const answer = startedDirectly(node);
    if (answer !== undefined) answers.push({ node, answer });
    else ts.forEachChild(node, findAnswers);
  };
  sources.forEach(findAnswers);

  const answered = new Set(answers.map(({ node }) => node));
  const uses = [];
  const messages = [];
  const visit = (node) => {
    if (isType(node) || requiredBy(node) || answered.has(node)) return;
    const isTest = !program.has(node.getSourceFile());
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) {
      // `import "dotenv/config"`, `export { x } from "pkg"`: run by loading.
      const from = node.moduleSpecifier?.text;
      const isLoaded = ts.isImportDeclaration(node) ? node.importClause === undefined
        : !node.isTypeOnly && !(node.exportClause?.elements?.every((e) => e.isTypeOnly) ?? false);
      if (from !== undefined && isLoaded && isOutside(from)) uses.push({ node, name: from, isTest });
      return;
    }
    const name = replacedBy(node) ?? useAt(node);
    if (name !== undefined) uses.push({ node, name, isTest });
    if (isMessageFirst(node) && node.operatorToken.kind === ts.SyntaxKind.BarBarToken && isError(node.right)) messages.push(node);
    ts.forEachChild(node, visit);
  };
  /** What only Node can do, each `error.message || error`, and what is
   * printed. Ask when the modules are read: the checker puts the members of a
   * union in the order their types are made, and the fields of
   * `{ [P in Level]: number }` follow it. Following the errors asks for the
   * type of every call, so doing that first changed the keys of the JSON the
   * program writes. */
  const findUses = () => {
    follow();
    sources.forEach(visit);
    return { uses, packages, messages, prints };
  };
  return { answers, findUses };
}
