// What `console.log` shows of a value (issue #268): the keys in the order
// they were made, the name of the class, a key that holds `undefined` but
// not one that is missing. A Rust struct knows none of these, so the prompt
// says the shape of each printed value (`Task { id: number, note: string }`).
//
// A shape is said only where it is certain: a text, a number, a boolean, a
// date, what `JSON.parse` gave as it is, an object of which the program
// shows every place that makes one, and lists of these. Anything else stops
// the conversion with a reason.

import ts from "typescript";

import { ANY, madeObjects } from "./made_objects.mjs";
import { bare, isAccess, keyOf } from "./syntax.mjs";

const { TypeFlags } = ts;
const NO_VALUE = TypeFlags.Undefined | TypeFlags.Void;
const NOT_OBJECT = TypeFlags.StringLike | TypeFlags.NumberLike | TypeFlags.BooleanLike | TypeFlags.Null | NO_VALUE;
/** `console.log("%s of %s", a, b)`; `format_log` stops for a text only the
 * running program knows. */
const DIRECTIVE = /%[sdifjoOc%]/;
/** What Node gives as text, a number, a boolean or a list of texts. Its
 * types are not known here: all of it is `any`. */
const TEXTS = new Set([
  ...["join", "resolve", "relative", "normalize", "dirname", "basename", "extname", "isAbsolute", "format", "sep", "delimiter"].map((name) => `path.${name}`),
  "fs.readFileSync", "fs.existsSync", "fs.readdirSync", "process.cwd", "process.platform", "process.exitCode", "process.stdin.isTTY",
  "process.argv", "os.homedir", "os.tmpdir", "os.platform", "os.EOL", "url.fileURLToPath",
]);
/** Objects of Node of which only a part is one of these. */
const PARTS = new Set([
  "path.parse", "process.env", "process.stdout", "process.stderr", "fs.statSync", "fs.lstatSync", "fs.constants", "fs/promises.constants",
  "readline.createInterface", "crypto.createHash",
]);
/** The name of what already stops the conversion where it is used. */
export const STOPS = "stops";
/** Functions of `Object` and `Array` that give the parts of an object. */
const LISTS = new Set(["Object.entries", "Object.values", "Object.keys", "Array.from"]);
/** Methods of a text, a number or a list that give one of these, or an item. */
const PLAIN_METHODS = new Set([
  "trim", "trimStart", "trimEnd", "toUpperCase", "toLowerCase", "split", "slice", "substring", "padStart", "padEnd", "repeat", "replace", "replaceAll",
  "charAt", "charCodeAt", "codePointAt", "at", "concat", "join", "toString", "toFixed", "includes", "startsWith", "endsWith", "indexOf", "lastIndexOf",
  "localeCompare", "toLocaleString", "toLocaleUpperCase", "toLocaleLowerCase", "normalize",
  "map", "filter", "flatMap", "flat", "find", "findLast", "findIndex", "findLastIndex", "some", "every", "reduce", "sort", "reverse", "toSorted", "toReversed", "pop", "shift",
]);
/** What of an error is a text or a number; another key may be a field of a
 * class of the program. */
const ERROR_TEXTS = new Set(["message", "name", "code", "errno", "syscall", "path"]);
/** The dates of `fs.statSync(path)`. */
const FILE_DATES = new Set(["atime", "mtime", "ctime", "birthtime"]);
/** Functions that make a text, a number or a boolean of anything. */
const PLAIN_FUNCTIONS = new Set(["String", "Number", "Boolean", "parseInt", "parseFloat"]);
/** Shapes the prompt need not say: the code shows them. */
const PLAIN = new Set(["string", "number", "boolean"]);
/** How many objects and arrays one shape may have. */
const MAX_PARTS = 60;
/** How long the text of a shape may be: types that share a part repeat it. */
const MAX_SHAPE = 2000;
/** How many names a value is followed through. */
const MAX_NAMES = 8;
/** How much of an argument the prompt repeats. */
const MAX_TEXT = 60;

/** `text` on one line, the start of a long one. */
const shortly = (text) => {
  const all = [...text.replace(/\s+/g, " ")];
  return all.length > MAX_TEXT ? `${all.slice(0, MAX_TEXT).join("")}...` : all.join("");
};

/** Thrown with what a value is that cannot be shown as Node does. */
class Refused extends Error {}
const refuse = (what) => {
  throw new Refused(what);
};

/** `shapesOf(args)`: `{ shapes }`, the `{ text, shape }` of the arguments of
 * `console.log` whose shape is not plain (none at all for one text), or
 * `{ why }`. `isText(type)`: `console.log` shows it as it is. */
export function printedShapes({ checker, sources, inProgram, symbolOf, isOnlyError, isMessageFirst, memberOf }) {
  const typeAt = (node) => checker.getTypeAtLocation(node);
  const partsOf = (type) => (type.isUnion() ? type.types : [type]);
  const isObject = (type) => (type.flags & TypeFlags.Object) !== 0;
  const isMissing = (type) => partsOf(type).some((t) => (t.flags & NO_VALUE) !== 0);
  const isOptional = (p) => (p.flags & ts.SymbolFlags.Optional) !== 0;
  const isFunction = (type) => type.getCallSignatures().length > 0 || type.getConstructSignatures().length > 0;
  const hasModifier = (node, kind) => node.modifiers?.some((m) => m.kind === kind) ?? false;
  /** The checker is slow on literals inside literals: do not ask it. */
  const isWritten = (e) => ts.isObjectLiteralExpression(e) || ts.isArrayLiteralExpression(e) || ts.isFunctionLike(e);
  const isSum = (e) => ts.isBinaryExpression(e) && e.operatorToken.kind === ts.SyntaxKind.PlusToken;
  const nameOf = (node) => (node.name === undefined ? undefined
    : ts.isIdentifier(node.name) || ts.isStringLiteralLike(node.name) || ts.isNumericLiteral(node.name) ? node.name.text : undefined);
  const placeOf = (node) => {
    const source = node.getSourceFile();
    return `${source.fileName.split("/").at(-1)}:${source.getLineAndCharacterOfPosition(node.getStart()).line + 1}`;
  };

  let found;
  /** What the program makes, asked for once. `isMixed`: something may be
   * put into what `JSON.parse` gave. */
  const made = () => {
    if (found !== undefined) return found;
    found = { ...madeObjects({ checker, sources, inProgram, symbolOf, memberOf }) };
    found.isMixed = found.isKnownChanged || found.openWrites.length > 0;
    for (const target of found.openWrites) {
      // `(task as any).note = "x"`: a key no type tells.
      if (!isFromOutside(target.expression, true) && (found.isPassedOn || isObject(typeAt(bare(target.expression))))) found.odd ??= shortly(target.getText());
    }
    return found;
  };

  // --------------------------------------------- the keys of an object

  const orders = new Map(); // id of a type -> its keys, or why they are not certain
  const following = new Set();
  /** The keys that every object of `type` has, or may have, in the order
   * they are made; refused when that is not certain. */
  const keysInOrder = (type) => {
    const id = made().idOf(type);
    if (following.has(id)) refuse("objects made of one another with `...x`");
    if (!orders.has(id)) {
      following.add(id);
      try {
        const cls = type.symbol?.valueDeclaration;
        orders.set(id, cls !== undefined && ts.isClassLike(cls) ? fieldsOf(type, cls) : orderOf(type));
      } catch (error) {
        if (!(error instanceof Refused)) throw error;
        orders.set(id, error);
      } finally {
        following.delete(id);
      }
    }
    const keys = orders.get(id);
    if (keys instanceof Refused) throw keys;
    return keys;
  };
  /** Refuses a type that gets objects the program does not show. */
  const checkMade = (type, what) => {
    const { odd, isUnsure, hasMore } = made();
    if (odd !== undefined) refuse(`an object, where the program has \`${odd}\``);
    if (isUnsure(type)) refuse(`${what} that may be made where its keys are not known`);
    if (hasMore(type)) refuse(`${what} that may have more keys than its type`);
  };
  /** Refuses a type whose objects lose a key, or get one that is not always
   * there. `isFixed(name)`: the key is always there. */
  const checkWrites = (type, what, isFixed) => {
    for (const { type: written, key, isGone } of made().writesTo(type)) {
      if (isGone) refuse(`${what}${key === undefined ? " whose keys" : `, whose \`${key}\``} may be deleted`);
      if (key === undefined || !isFixed(key)) refuse(`${what}${key === undefined ? " whose keys are" : `, whose \`${key}\` is`} set later`);
      // `holder.task = { id: 1 }`, where another type says what `task` is.
      const [own, other] = [type, written].map((t) => checker.getPropertyOfType(t, key));
      if (other !== undefined && own !== other && made().idOf(written) !== made().idOf(type)
        && partsOf(checker.getTypeOfSymbol(other)).some((t) => (t.flags & NOT_OBJECT) === 0)) refuse(`${what}, whose \`${key}\` is set later`);
    }
  };
  /** Whether a value may be `undefined`: also what is read from a list or a
   * record, whose type does not say so, and one nobody knows. */
  const mayBeUndefined = (e, names = 0) => {
    e = bare(e);
    if (isWritten(e) || isSum(e)) return false;
    if (ts.isConditionalExpression(e)) return mayBeUndefined(e.whenTrue, names) || mayBeUndefined(e.whenFalse, names);
    if (ts.isBinaryExpression(e) && [ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken].includes(e.operatorToken.kind)) return mayBeUndefined(e.right, names);
    if (isMissing(typeAt(e)) || (typeAt(e).flags & ANY) !== 0 || ts.isElementAccessExpression(e)) return true;
    const decl = ts.isIdentifier(e) ? symbolOf(e)?.valueDeclaration : undefined;
    if (decl !== undefined && ts.isBindingElement(decl)) return decl.initializer === undefined && ts.isArrayBindingPattern(decl.parent);
    return decl !== undefined && ts.isVariableDeclaration(decl) && decl.initializer !== undefined && (names > MAX_NAMES || mayBeUndefined(decl.initializer, names + 1));
  };
  /** The keys that the object literal makes, in order: `missing`, those that
   * may hold `undefined`; `isSelf`, it starts with `...x` of the `type`
   * asked for. Refused when they are not certain. */
  const keysOf = (literal, type) => {
    const keys = { all: [], missing: new Set(), isSelf: false };
    const put = (name, mayLack) => {
      if (!keys.all.includes(name)) keys.all.push(name);
      if (mayLack) keys.missing.add(name);
      else keys.missing.delete(name);
    };
    const unknown = () => refuse(`an object whose keys ${placeOf(literal)} does not settle`);
    for (const p of literal.properties) {
      if (!ts.isSpreadAssignment(p)) {
        // Node shows `[Getter]` and not the value.
        if (ts.isAccessor(p)) refuse("an object with a getter or a setter");
        const name = nameOf(p);
        if (name === undefined || name === "__proto__") unknown();
        const value = ts.isPropertyAssignment(p) ? p.initializer : ts.isShorthandPropertyAssignment(p) ? p.name : undefined;
        put(name, value !== undefined && mayBeUndefined(value));
        continue;
      }
      // `...x`: only where `x` always has all of its keys.
      const from = typeAt(p.expression);
      if (!isObject(from) || isFunction(from) || made().isMapped(from) || !from.symbol?.declarations?.some(inProgram)) unknown();
      const isClass = ts.isClassLike(from.symbol.valueDeclaration ?? p);
      const properties = checker.getPropertiesOfType(from);
      if (checker.getIndexInfosOfType(from).length > 0 || (!isClass && properties.some(isOptional))) unknown();
      if (made().idOf(from) === made().idOf(type)) {
        if (keys.all.length > 0) unknown();
        keys.isSelf = true;
        properties.forEach((q) => put(q.name, isMissing(checker.getTypeOfSymbol(q))));
      } else for (const name of keysInOrder(from)) put(name, isMissing(checker.getTypeOfSymbol(checker.getPropertyOfType(from, name))));
    }
    return keys;
  };
  const names = new Map();
  /** The names a literal has, certain or not. */
  const namesIn = (literal) => {
    if (!names.has(literal)) {
      names.set(literal, new Set(literal.properties.some(ts.isSpreadAssignment)
        ? checker.getPropertiesOfType(typeAt(literal)).map((p) => p.name) : literal.properties.map(nameOf)));
    }
    return names.get(literal);
  };
  const orderOf = (type) => {
    const what = "an object";
    const properties = new Map(checker.getPropertiesOfType(type).map((p) => [p.name, p]));
    const isFixed = (name) => properties.has(name) && !isOptional(properties.get(name));
    checkMade(type, what);
    checkWrites(type, what, isFixed);
    const needed = [...properties.keys()].filter(isFixed);
    const all = [];
    for (const literal of made().literals) {
      const has = namesIn(literal);
      // One with more keys: `hasMore` tells whether it gets here.
      if (!needed.every((name) => has.has(name)) || [...has].some((name) => name !== undefined && !properties.has(name))) continue;
      const { all: keys, missing, isSelf } = keysOf(literal, type);
      const unset = keys.find((name) => missing.has(name) && !isFixed(name));
      if (unset !== undefined) refuse(`an object whose \`${unset}\` may be missing or undefined`);
      if (!isSelf) all.push({ keys, literal });
    }
    if (all.length === 0) refuse("an object that no `{ .. }` of the program shows");
    const longest = all.reduce((most, { keys }) => (keys.length > most.length ? keys : most), []);
    const order = [...new Set([...longest, ...properties.keys()])];
    for (const { keys, literal } of all) {
      if (order.filter((name) => keys.includes(name)).some((name, i) => name !== keys[i])) refuse(`an object whose keys ${placeOf(literal)} writes in another order`);
    }
    return order;
  };
  /** The fields in the order Node makes them: those of the parent, the
   * parameters of the constructor that are fields, then the declared ones. */
  const fieldsOf = (type, cls) => {
    const { classes } = made();
    const chain = [];
    for (let at = cls; at !== undefined && !chain.includes(at); at = classes.find((c) => c.node === at)?.parent) {
      if (at === null) refuse(`an object of the class ${cls.name?.text}, whose parent is not a class of the program`);
      chain.unshift(at);
    }
    if (!ts.isClassDeclaration(cls) || cls.name === undefined) refuse("an object of a class without a name");
    const what = `an object of the class ${cls.name.text}`;
    if (classes.some((c) => c.parent === cls)) refuse(`${what} or of one below it`);
    if (checker.getIndexInfosOfType(type).length > 0) refuse(`${what}, whose keys its type does not tell`);
    checkMade(type, what);
    const fields = new Set();
    for (const at of chain) {
      for (const maker of at.members.filter(ts.isConstructorDeclaration).filter((m) => m.body !== undefined)) {
        if (returnsOf(maker.body).length > 0) refuse(`${what}, whose constructor gives another object`);
        for (const p of maker.parameters) if (ts.isParameterPropertyDeclaration(p, p.parent)) fields.add(p.name.text);
      }
      for (const member of at.members) {
        const isStatic = hasModifier(member, ts.SyntaxKind.StaticKeyword);
        if (isStatic ? nameOf(member) === "name" : member.name !== undefined && ts.isComputedPropertyName(member.name) && nameOf(member) === undefined) {
          refuse(`${what}, which can say how it is shown`);
        }
        if (isStatic || !ts.isPropertyDeclaration(member) || ts.isPrivateIdentifier(member.name)) continue;
        if ([ts.SyntaxKind.DeclareKeyword, ts.SyntaxKind.AccessorKeyword].some((kind) => hasModifier(member, kind))) refuse(`${what} with a field that is not its own`);
        fields.add(nameOf(member));
      }
    }
    const isAccessor = (name) => ((checker.getPropertyOfType(type, name)?.flags ?? 0) & ts.SymbolFlags.Accessor) !== 0;
    checkWrites(type, what, (name) => fields.has(name) || name.startsWith("#") || isAccessor(name));
    return [...fields];
  };

  // --------------------------------------------------------- the shapes

  let parts = 0;
  const countPart = () => {
    parts += 1;
    if (parts > MAX_PARTS) refuse("a value of many parts");
  };
  const noLonger = (shape) => (shape.length > MAX_SHAPE ? refuse("a value of many parts") : shape);
  const shapes = new Map();
  const shapeOf = (type, inside = []) => {
    if (type.isUnion() && (type.flags & TypeFlags.BooleanLike) === 0) {
      if (type.types.filter(isObject).length > 1) refuse("one of several objects");
      const each = new Set(type.types.map((t) => shapeOf(t, inside)));
      if (each.has("null") && each.has("undefined")) refuse("null or undefined");
      const isNothing = (shape) => shape === "null" || shape === "undefined";
      return [...each].sort((a, b) => isNothing(a) - isNothing(b)).join(" | ");
    }
    if ((type.flags & TypeFlags.StringLike) !== 0) return "string";
    if ((type.flags & TypeFlags.NumberLike) !== 0) return "number";
    if ((type.flags & TypeFlags.BooleanLike) !== 0) return "boolean";
    if ((type.flags & TypeFlags.Null) !== 0) return "null";
    if ((type.flags & (NO_VALUE | TypeFlags.Never)) !== 0) return "undefined";
    if (!isObject(type)) refuse(`a value of the type ${checker.typeToString(type)}`);
    if (isFunction(type)) refuse("a function");
    if (inside.includes(type)) refuse("an object that can hold one like itself");
    if (!shapes.has(type)) {
      countPart();
      shapes.set(type, noLonger(objectShape(type, [...inside, type])));
    }
    return shapes.get(type);
  };
  const listOf = (shape) => (shape.includes(" | ") ? `(${shape})[]` : `${shape}[]`);
  const written = (name, shape, optional = false) => `${/^[a-zA-Z_$][\w$]*$/.test(name) ? name : JSON.stringify(name)}${optional ? "?" : ""}: ${shape}`;
  const objectShape = (type, inside) => {
    const { isUnsure, hasHoles, isMapped, groups } = made();
    if (checker.isArrayType(type)) {
      if (hasHoles(type)) refuse("an array that may have empty places");
      const item = shapeOf(checker.getTypeArguments(type)[0], inside);
      return isUnsure(type) ? refuse("an array that may be the match of a pattern") : listOf(item);
    }
    if (checker.isTupleType(type)) {
      if (type.target.elementFlags.some((flag) => flag !== ts.ElementFlags.Required)) refuse("an array of no fixed length");
      if (hasHoles(type)) refuse("an array that may have empty places");
      return `[${checker.getTypeArguments(type).map((t) => shapeOf(t, inside)).join(", ")}]`;
    }
    const declarations = type.symbol?.declarations ?? [];
    const name = type.symbol?.name;
    // `Argv`: `process.argv`, where the checker knows its type.
    if (!isMapped(type) && !declarations.some(inProgram)) {
      if (name === "Date" && isUnsure(type)) refuse("a Date that may be a text of JSON");
      return { Date: "Date", Argv: "string[]" }[name] ?? refuse(name?.startsWith("__") ? "an object a library function makes" : `a ${name}`);
    }
    if (declarations.some(ts.isSourceFile)) refuse("a module");
    const cls = type.symbol?.valueDeclaration;
    const all = checker.getPropertiesOfType(type);
    if (cls === undefined || !ts.isClassLike(cls)) {
      const infos = checker.getIndexInfosOfType(type);
      if (infos.length === 1 && all.length === 0) {
        if (groups) refuse("an object that may be the groups of a match");
        checkMade(type, "an object");
        return `{ [key: string]: ${shapeOf(infos[0].type, inside)} }`;
      }
      if (isMapped(type) || infos.length > 0 || all.length === 0) refuse(`a value of the type ${checker.typeToString(type)}`);
      if (all.some((p) => p.name.startsWith("__@"))) refuse("an object with a symbol");
      if (all.some((p) => (p.flags & (ts.SymbolFlags.Method | ts.SymbolFlags.Accessor)) !== 0)) refuse("an object with a function");
    }
    const isInstance = cls !== undefined && ts.isClassLike(cls);
    const each = keysInOrder(type).map((key) => {
      const p = checker.getPropertyOfType(type, key);
      const held = checker.getTypeOfSymbol(p);
      const mayLack = isOptional(p) && !isInstance;
      return written(key, shapeOf(mayLack ? withoutUndefined(held) : held, inside), mayLack);
    });
    const shape = each.length === 0 ? "{}" : `{ ${each.join(", ")} }`;
    return isInstance ? `${name} ${shape}` : shape;
  };
  const withoutUndefined = (type) => {
    const isNullable = partsOf(type).some((t) => (t.flags & TypeFlags.Null) !== 0);
    return isNullable ? refuse("an object with a key that may be missing or null") : checker.getNonNullableType(type);
  };
  /** Whether an `any` or `unknown` value is what `JSON.parse` or a function
   * of Node in `TEXTS` gave, or a part of it: no class, date or function of
   * the program is in it. `within`: only a part of `e` is asked for. What
   * stops the conversion anyway is not named twice. */
  const isFromOutside = (e, within = false) => comesFrom(e, within, true);
  /** The same without `JSON.parse`: no object is in it. */
  const isOfTexts = (e) => comesFrom(e, false, false);
  let isJsonTaken = true;
  const comesFrom = (e, within, takesJson) => {
    const before = isJsonTaken;
    isJsonTaken = takesJson;
    try {
      return isKnown(e, within);
    } finally {
      isJsonTaken = before;
    }
  };
  const isKnown = (e, within = false) => {
    e = bare(e);
    // `const a1 = a0; const a2 = a1; ..`, however many
    const passed = new Set();
    for (let next = nameGiven(e); next !== undefined && !passed.has(next); next = nameGiven(e)) passed.add(e = next);
    const known = outside[(within ? 2 : 0) + (isJsonTaken ? 1 : 0)];
    if (!known.has(e)) {
      known.set(e, false); // one that needs itself
      known.set(e, comesFromOutside(e, within));
    }
    return known.get(e);
  };
  /** `a` for the name `b` of `const b = a`. */
  const nameGiven = (e) => {
    const decl = ts.isIdentifier(e) ? symbolOf(e)?.valueDeclaration : undefined;
    if (decl === undefined || !ts.isVariableDeclaration(decl) || !ts.isIdentifier(decl.name) || decl.initializer === undefined) return undefined;
    const from = bare(decl.initializer);
    return ts.isIdentifier(from) && (ts.getCombinedNodeFlags(decl) & ts.NodeFlags.Const) !== 0 ? from : undefined;
  };
  const outside = [new Map(), new Map(), new Map(), new Map()];
  const comesFromOutside = (e, within) => {
    const isPlain = (x) => isKnown(x) || partsOf(typeAt(x)).every((t) => (t.flags & NOT_OBJECT) !== 0);
    /** Every value `fn` gives. */
    const givesPlain = (fn) => fn.body !== undefined && (ts.isBlock(fn.body) ? returnsOf(fn.body) : [fn.body]).every(isPlain);
    if (ts.isCallExpression(e) && LISTS.has(e.expression.getText())) return within && e.arguments.length === 1 && isKnown(e.arguments[0], true);
    if ((typeAt(e).flags & ANY) === 0) return false;
    if (ts.isAwaitExpression(e)) return isKnown(e.expression, within);
    if (ts.isConditionalExpression(e)) return isPlain(e.whenTrue) && isPlain(e.whenFalse);
    if (ts.isBinaryExpression(e)) {
      // `a + b + c + ..` is a tree as deep as it is long.
      const operands = [];
      let left = e;
      for (; ts.isBinaryExpression(left); left = bare(left.left)) operands.push(left.right);
      return isPlain(left) && operands.every(isPlain);
    }
    if (ts.isCallExpression(e)) {
      const callee = bare(e.expression);
      const name = memberOf(callee);
      // `readFileSync(path)` gives bytes, `readdirSync(path, options)` objects.
      const isText = name === "fs.readdirSync" ? e.arguments.length < 2 : name !== "fs.readFileSync" || e.arguments.length > 1;
      if (name !== undefined) return name === STOPS || (within && PARTS.has(name)) || (TEXTS.has(name) && isText);
      const decl = checker.getResolvedSignature(e)?.declaration;
      if (decl !== undefined && inProgram(decl)) return givesPlain(decl);
      if (!isAccess(callee)) return false;
      const method = keyOf(callee);
      // A second argument of `JSON.parse` may make dates.
      if (callee.expression.getText() === "JSON") return isJsonTaken && method === "parse" && e.arguments.length === 1;
      if (method === "update") return within && isKnown(callee.expression, true);
      if (method === "toString" && isBytes(callee.expression)) return true;
      // `text.trim()`, `rows.map((row) => row.name)`; `hash.digest()` gives bytes.
      return (PLAIN_METHODS.has(method) || (method === "digest" && e.arguments.length > 0)) && isKnown(callee.expression, true)
        && e.arguments.every((arg) => (ts.isArrowFunction(arg) || ts.isFunctionExpression(arg) ? givesPlain(arg)
          : isPlain(arg) || (ts.isIdentifier(arg) && PLAIN_FUNCTIONS.has(arg.text))));
    }
    const name = memberOf(e);
    if (name !== undefined) return name === STOPS || TEXTS.has(name) || (within && PARTS.has(name));
    if (isAccess(e)) {
      const of = bare(e.expression);
      if (ts.isIdentifier(of) && isOnlyError(symbolOf(of)?.valueDeclaration)) return ERROR_TEXTS.has(keyOf(e));
      if (FILE_DATES.has(keyOf(e))) return false;
    }
    // `rows[last]`: the name is not the one of a property.
    const named = ts.isPropertyAccessExpression(e) ? e.name : ts.isElementAccessExpression(e) && !ts.isStringLiteralLike(e.argumentExpression) ? undefined : e.argumentExpression ?? e;
    const decl = named && symbolOf(named)?.valueDeclaration;
    if (decl === undefined) return isAccess(e) && isKnown(e.expression, true);
    if (isOnlyError(decl)) return !within;
    // `const [, , name] = process.argv`, `const { name } = JSON.parse(..)`
    let outer = decl;
    while (ts.isBindingElement(outer)) {
      if (outer.initializer !== undefined && !isPlain(outer.initializer)) return false;
      outer = outer.parent.parent;
    }
    return isDeclaredOutside(outer, within || outer !== decl);
  };
  /** `readFileSync(path)`, or a name for it: Node shows a `Buffer`, but
   * `.toString()` makes a text of it. */
  const isBytes = (e) => {
    const decl = ts.isIdentifier(bare(e)) ? symbolOf(bare(e))?.valueDeclaration : undefined;
    const isConst = decl !== undefined && ts.isVariableDeclaration(decl) && (ts.getCombinedNodeFlags(decl) & ts.NodeFlags.Const) !== 0;
    const from = bare(isConst && decl.initializer !== undefined ? decl.initializer : e);
    return ts.isCallExpression(from) && memberOf(bare(from.expression)) === "fs.readFileSync";
  };
  const isDeclaredOutside = (decl, within) => {
    if (ts.isParameter(decl)) {
      // `lines.forEach((line) => ..)`, `rl.question(text, (answer) => ..)`
      const call = decl.parent.parent;
      return ts.isCallExpression(call) && isAccess(call.expression) && keyOf(call.expression) !== "reduce" && call.arguments.includes(decl.parent)
        && isKnown(call.expression.expression, true);
    }
    if (ts.isPropertyDeclaration(decl)) {
      return decl.type === undefined && decl.initializer !== undefined && isKnown(decl.initializer, within)
        && !made().writesTo(typeAt(decl.parent)).some(({ key }) => key === undefined || key === nameOf(decl));
    }
    if (!ts.isVariableDeclaration(decl) || !ts.isVariableDeclarationList(decl.parent) || (decl.parent.flags & ts.NodeFlags.Const) === 0) return false;
    const { parent } = decl.parent;
    return ts.isForOfStatement(parent) ? isKnown(parent.expression, true) : decl.initializer !== undefined && isKnown(decl.initializer, within);
  };
  /** The values of the `return` statements in `body`. */
  const returnsOf = (body) => {
    const found = [];
    const visit = (node) => {
      if (ts.isFunctionLike(node)) return;
      if (ts.isReturnStatement(node) && node.expression !== undefined) found.push(node.expression);
      ts.forEachChild(node, visit);
    };
    visit(body);
    return found;
  };

  const shapeAt = (e) => {
    while (ts.isParenthesizedExpression(e)) e = e.expression;
    if (isWritten(e)) countPart();
    if (ts.isArrayLiteralExpression(e) && e.elements.some(ts.isOmittedExpression)) refuse("an array that may have empty places");
    if (ts.isArrayLiteralExpression(e) && e.elements.length > 0 && !e.elements.some(ts.isSpreadElement)) {
      const each = e.elements.map(shapeAt);
      return each.every((shape) => shape === each[0]) ? listOf(each[0]) : `[${each.join(", ")}]`;
    }
    if (ts.isObjectLiteralExpression(e)) {
      const each = e.properties.map((p) => {
        const name = nameOf(p);
        if (name === undefined || name === "__proto__") refuse("an object with a key written as `...x` or `[key]`");
        if (!ts.isPropertyAssignment(p) && !ts.isShorthandPropertyAssignment(p)) refuse("an object with a function");
        return written(name, shapeAt(ts.isPropertyAssignment(p) ? p.initializer : p.name));
      });
      return each.length === 0 ? "{}" : `{ ${each.join(", ")} }`;
    }
    // The error itself is only printed where its message is empty.
    if (isMessageFirst(e) && (typeAt(e.right).flags & ANY) === 0) {
      return [...new Set(["string", ...partsOf(typeAt(e.right)).filter((t) => !isObject(t)).map((t) => shapeOf(t))])].join(" | ");
    }
    if ((typeAt(e).flags & ANY) === 0) return shapeOf(typeAt(e));
    if (isOfTexts(e)) return "any";
    if (!isFromOutside(e)) refuse(`a value of the type ${checker.typeToString(typeAt(e))}`);
    return made().isMixed ? refuse("a value of the type any, where the program puts something into one") : "any";
  };
  const hasDirective = (e) => (ts.isStringLiteralLike(e) ? DIRECTIVE.test(e.text)
    : ts.isTemplateExpression(e) && [e.head, ...e.templateSpans.map((span) => span.literal)].some((part) => DIRECTIVE.test(part.text)));

  const isText = (type) => partsOf(type).every((t) => (t.flags & TypeFlags.StringLike) !== 0);
  const shapesOf = (args) => {
    parts = 0;
    try {
      if (args.length > 1 && hasDirective(bare(args[0]))) refuse("a text with `%`");
      const each = args.map((arg) => ({ text: shortly(arg.getText()), shape: noLonger(shapeAt(ts.isSpreadElement(arg) ? arg.expression : arg)) }));
      return { shapes: each.filter(({ shape }) => !PLAIN.has(shape)) };
    } catch (error) {
      if (!(error instanceof Refused)) throw error;
      return { why: error.message };
    }
  };
  return { shapesOf, isText };
}
