// What `console.log` shows of a value (issue #268): the keys in the order
// they were made, the name of the class, a key that holds `undefined` but
// not one that is missing. A Rust struct knows none of these, so the prompt
// says the shape of each printed value (`Task { id: number, note?: string }`).
// A value whose shape the types and the objects the program makes do not
// settle stops the conversion.

import ts from "typescript";

import { bare, isAccess, keyOf } from "./syntax.mjs";

const { TypeFlags } = ts;
const ANY = TypeFlags.Any | TypeFlags.Unknown;
const NO_VALUE = TypeFlags.Undefined | TypeFlags.Void;
const NOT_OBJECT = TypeFlags.StringLike | TypeFlags.NumberLike | TypeFlags.BooleanLike | TypeFlags.Null | NO_VALUE;
/** `console.log("%s of %s", a, b)`; `format_log` stops for a text only the
 * running program knows. */
const DIRECTIVE = /%[sdifjoOc%]/;
/** Functions that make objects Node shows in another way, or keys it does
 * not show. */
const MAKES_ODD = new Set(["create", "groupBy", "setPrototypeOf", "defineProperty", "defineProperties"]);
/** Lists of texts that Node shows with more: `[ 'a1', '1', index: 0, .. ]`. */
const MATCHES = new Set(["RegExpMatchArray", "RegExpExecArray", "TemplateStringsArray"]);
/** What Node gives as text, a number, a boolean or a list of texts. Its
 * types are not known here: all of it is `any`. */
const TEXTS = new Set([
  ...["join", "resolve", "relative", "normalize", "dirname", "basename", "extname", "isAbsolute", "format", "sep", "delimiter"].map((name) => `path.${name}`),
  "fs.readFileSync", "fs.existsSync", "fs.readdirSync", "process.cwd", "process.platform", "process.exitCode", "process.stdin.isTTY",
  "process.argv", "os.homedir", "os.tmpdir", "os.platform", "os.EOL", "url.fileURLToPath",
]);
/** Objects of Node of which only a part is one of these. */
const PARTS = new Set(["process.env", "process.stdout", "process.stderr", "fs.statSync", "fs.lstatSync", "readline.createInterface", "crypto.createHash"]);
/** The name of what already stops the conversion where it is used. */
export const STOPS = "stops";
/** Functions of `Object` and `Array` that give the parts of an object. */
const LISTS = new Set(["Object.entries", "Object.values", "Object.keys", "Array.from"]);
/** Shapes the prompt need not say: the code shows them. */
const PLAIN = new Set(["string", "number", "boolean"]);
/** How many objects and arrays one shape may have. */
const MAX_PARTS = 60;
/** How long the text of a shape may be: types that share a part repeat it. */
const MAX_SHAPE = 2000;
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
export function printedShapes({ checker, sources, inProgram, symbolOf, isHeld, isMessageFirst, memberOf }) {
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

  // ---------------------------------------------- what the program makes

  /** The class `cls` extends: `undefined` for none, `null` for one that is
   * not a class of the program. */
  const parentOf = (cls) => {
    const parent = cls.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword)?.types[0]?.expression;
    if (parent === undefined) return undefined;
    let symbol = ts.isIdentifier(parent) ? symbolOf(parent) : undefined;
    if (symbol !== undefined && (symbol.flags & ts.SymbolFlags.Alias) !== 0) symbol = checker.getAliasedSymbol(symbol);
    const decl = symbol?.valueDeclaration;
    return decl !== undefined && ts.isClassDeclaration(decl) && inProgram(decl) ? decl : null;
  };
  let made;
  /** Every object literal and class, the properties set or deleted after
   * their object was made, the types given to `any` values (`read`), and
   * what makes no shape certain. */
  const madeByProgram = () => {
    if (made !== undefined) return made;
    made = { literals: [], classes: [], later: new Set(), odd: undefined, holes: false, read: new Set(), isMixed: false, matches: false, groups: false };
    const parses = sources.some((source) => /JSON|structuredClone/.test(source.text));
    const matches = sources.some((source) => /\bmatch|\bexec|TemplateStringsArray/.test(source.text));
    const laterAt = (access) => {
      if (!isAccess(access)) return;
      const key = keyOf(access);
      const object = checker.getNonNullableType(typeAt(access.expression));
      if (checker.isArrayType(object)) return;
      // `(task as any).note = "x"`: a key its type does not have.
      if ((object.flags & ANY) !== 0 && isObject(typeAt(bare(access.expression)))) made.odd ??= shortly(access.getText());
      for (const p of key === undefined ? checker.getPropertiesOfType(object) : [checker.getPropertyOfType(object, key)]) {
        if (p?.valueDeclaration !== undefined && (key !== undefined || isOptional(p))) made.later.add(p.valueDeclaration);
      }
    };
    const isMatch = (type) => partsOf(type).some((t) => MATCHES.has(t.symbol?.name));
    /** `text.match(/a/g) ?? []`: with `g` a list of texts and no more. */
    const isGlobalMatch = (e) => {
      e = bare(e);
      if (ts.isBinaryExpression(e)) return isGlobalMatch(e.left);
      const [pattern] = ts.isCallExpression(e) && keyOf(bare(e.expression)) === "match" ? e.arguments : [];
      return pattern !== undefined && ts.isRegularExpressionLiteral(pattern) && /g[a-z]*$/.test(pattern.text);
    };
    /** Whether `node` is only read a part of, or copied. */
    const isTaken = (node) => {
      let { parent } = node;
      for (; bare(parent) === bare(node); parent = parent.parent) node = parent;
      return (isAccess(parent) && parent.expression === node) || ts.isSpreadElement(parent) || ts.isSpreadAssignment(parent);
    };
    /** A list of texts, numbers and booleans, the same in an `any`. */
    const isPlainList = (type) => type.symbol?.name === "Argv" || (checker.isArrayType(type)
      && partsOf(checker.getTypeArguments(type)[0]).every((t) => (t.flags & NOT_OBJECT & ~NO_VALUE) !== 0));
    /** `data.tasks.push(task)`, `data.last = task`, where `data` is `any`. */
    const mix = (access, values) => {
      if (isAccess(access) && (typeAt(access.expression).flags & ANY) !== 0 && memberOf(access) === undefined
        && values.some((value) => partsOf(typeAt(value)).some((type) => isObject(type) && !isFunction(type) && !isPlainList(type)))) made.isMixed = true;
    };
    const visit = (node) => {
      if (ts.isTypeNode(node) && !ts.isExpressionWithTypeArguments(node)) return;
      if (ts.isObjectLiteralExpression(node)) made.literals.push(node);
      if (ts.isClassLike(node)) made.classes.push({ node, parent: parentOf(node), keys: new Set(checker.getPropertiesOfType(typeAt(node)).map((p) => p.name)) });
      if (ts.isDeleteExpression(node)) {
        const from = bare(node.expression);
        laterAt(from);
        if (isAccess(from) && checker.isArrayType(typeAt(from.expression))) made.holes = true;
      }
      if (ts.isOmittedExpression(node) && ts.isArrayLiteralExpression(node.parent)) made.holes = true;
      if (ts.isBinaryExpression(node) && node.operatorToken.kind >= ts.SyntaxKind.FirstAssignment
        && node.operatorToken.kind <= ts.SyntaxKind.LastAssignment) {
        laterAt(bare(node.left));
        mix(bare(node.left), [node.right]);
        // `rows.length = n` may leave empty places.
        if (isAccess(bare(node.left)) && keyOf(bare(node.left)) === "length" && node.right.getText() !== "0") made.holes = true;
      }
      if (ts.isCallOrNewExpression(node)) {
        const callee = bare(node.expression);
        mix(callee, node.arguments ?? []);
        if (isAccess(callee) && ts.isIdentifier(callee.expression) && callee.expression.text === "Object" && MAKES_ODD.has(keyOf(callee))) {
          made.odd ??= `Object.${keyOf(callee)}`;
        }
        // `Object.assign(task, { note: "x" })`: a new key goes last.
        if (isAccess(callee) && callee.getText() === "Object.assign" && node.arguments.length > 0) {
          const target = typeAt(node.arguments[0]);
          if (!node.arguments.slice(1).every((from) => isObject(typeAt(from)) && checker.getPropertiesOfType(typeAt(from)).every((p) => {
            const own = checker.getPropertyOfType(target, p.name);
            return own !== undefined && !isOptional(own);
          }))) made.odd ??= "Object.assign";
        }
        // `new Array(3)` has empty places until `.fill(..)` or `[...x]`.
        if (ts.isIdentifier(callee) && callee.text === "Array" && node.arguments?.length === 1
          && !isAccess(node.parent) && !ts.isSpreadElement(node.parent)) made.holes = true;
      }
      // `{} as Task`, `draft as Task`: the keys come later, in any order.
      if ((ts.isAsExpression(node) || ts.isTypeAssertionExpression(node)) && !ts.isConstTypeReference(node.type)) {
        const [from, to] = [typeAt(node.expression), typeAt(node)];
        if (isObject(from) && isObject(to) && !checker.isArrayType(to) && checker.getPropertiesOfType(to).some((p) => {
          const own = checker.getPropertyOfType(from, p.name);
          return !isOptional(p) && (own === undefined || isOptional(own));
        })) made.odd ??= shortly(`as ${node.type.getText()}`);
      }
      if (parses && ts.isExpression(node) && !isWritten(node) && !isSum(node) && (typeAt(node).flags & ANY) !== 0) {
        for (const type of [checker.getContextualType(node), ts.isAsExpression(node.parent) ? typeAt(node.parent) : undefined]) {
          if (type !== undefined) symbolsIn(type, made.read);
        }
      }
      if (matches && ts.isExpression(node) && !isWritten(node) && !isSum(node) && isMatch(typeAt(node)) && !isGlobalMatch(node)) {
        const type = checker.getContextualType(node);
        if (type !== undefined && partsOf(type).some((t) => checker.isArrayType(t))) made.matches = true;
      }
      if (matches && (isAccess(node) ? keyOf(node) === "groups" && isMatch(typeAt(node.expression)) && !isTaken(node)
        : ts.isBindingElement(node) && (node.propertyName ?? node.name).getText() === "groups")) made.groups = true;
      ts.forEachChild(node, visit);
    };
    sources.forEach(visit);
    return made;
  };
  /** Adds what `type` and the types in it are declared by. */
  const symbolsIn = (type, found, seen = new Set()) => {
    if (seen.has(type) || seen.size > MAX_PARTS) return;
    seen.add(type);
    if (type.isUnionOrIntersection()) type.types.forEach((t) => symbolsIn(t, found, seen));
    if (!isObject(type)) return;
    if (type.symbol !== undefined) found.add(type.symbol);
    if (checker.isArrayType(type) || checker.isTupleType(type)) checker.getTypeArguments(type).forEach((t) => symbolsIn(t, found, seen));
    else if (type.symbol?.declarations?.some(inProgram)) checker.getPropertiesOfType(type).forEach((p) => symbolsIn(checker.getTypeOfSymbol(p), found, seen));
    checker.getIndexInfosOfType(type).forEach((info) => symbolsIn(info.type, found, seen));
  };

  const keys = new Map();
  /** The keys a literal makes, in order: `optional` for one that `...x` may
   * not have, `missing` for one that may hold `undefined`. `isSure`: these
   * are all, in this order. */
  const keysOf = (literal) => {
    if (keys.has(literal)) return keys.get(literal);
    const found = { all: new Map(), isSure: true };
    keys.set(literal, found);
    const put = (name, optional, missing) => {
      const before = found.all.get(name);
      // `{ ...task, note: "x" }`: in its place or, when it had none, last.
      if (before?.optional && [...found.all.keys()].at(-1) !== name) found.isSure = false;
      found.all.set(name, { optional: optional && (before === undefined || before.optional), missing });
    };
    for (const p of literal.properties) {
      if (ts.isSpreadAssignment(p)) {
        const parts = partsOf(typeAt(p.expression));
        const [object, ...others] = parts.filter((t) => (t.flags & (TypeFlags.Undefined | TypeFlags.Null | TypeFlags.BooleanLike)) === 0);
        if (object === undefined || others.length > 0 || !isObject(object) || checker.getIndexInfosOfType(object).length > 0) found.isSure = false;
        else for (const q of checker.getPropertiesOfType(object)) put(q.name, isOptional(q) || parts.length > 1, isMissing(checker.getTypeOfSymbol(q)) && !isOptional(q));
      } else if (nameOf(p) === undefined || nameOf(p) === "__proto__") found.isSure = false;
      else {
        const value = ts.isPropertyAssignment(p) ? p.initializer : p.name;
        put(nameOf(p), false, !isWritten(value) && isMissing(typeAt(value)));
      }
    }
    return found;
  };
  /** The keys of an object of `type` in the order the program makes them;
   * refused when it may have others or make them in another order. `own`:
   * the literal the type was read from, whose variable takes only the same
   * keys. */
  const orderOf = (type, properties, own) => {
    const names = [...properties.keys()];
    const needed = names.filter((name) => !isOptional(properties.get(name)));
    const { literals, classes, later, read } = madeByProgram();
    const orders = [];
    for (const literal of literals) {
      const { all, isSure } = keysOf(literal);
      const given = [...all.keys()];
      const source = literal.getSourceFile();
      const at = `${source.fileName.split("/").at(-1)}:${source.getLineAndCharacterOfPosition(literal.getStart()).line + 1}`;
      if (!isSure) {
        if (own === undefined && (given.length === 0 || given.some((name) => properties.has(name)))) refuse(`an object whose keys ${at} does not settle`);
        continue;
      }
      if (!needed.every((name) => all.has(name)) || (own !== undefined && given.length !== names.length)) continue;
      if (given.some((name) => !properties.has(name))) refuse(`an object that may be the one of ${at} with more keys`);
      const unset = given.find((name) => isOptional(properties.get(name)) && all.get(name).missing);
      if (unset !== undefined) refuse(`an object whose \`${unset}\` may be missing or undefined`);
      orders.push({ given, at });
    }
    const cls = classes.find((c) => needed.every((name) => c.keys.has(name)));
    if (cls !== undefined) refuse(`an object that may be one of the class ${cls.node.name?.text ?? ""}`);
    // What JSON.parse read has the order of the type (`js::json_as`).
    const longest = read.has(type.symbol) ? [] : orders.reduce((most, { given }) => (given.length > most.length ? given : most), []);
    const order = [...new Set([...longest, ...names])];
    for (const { given, at } of orders) {
      if (order.filter((name) => given.includes(name)).some((name, i) => name !== given[i])) refuse(`an object whose keys ${at} writes in another order`);
    }
    // The last key is the last one also when it comes later.
    const moved = order.slice(0, -1).find((name) => isOptional(properties.get(name)) && later.has(properties.get(name).valueDeclaration));
    if (moved !== undefined) refuse(`an object whose \`${moved}\` is set later`);
    return order;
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
    const { odd, holes, matches, groups } = madeByProgram();
    if (checker.isArrayType(type)) {
      if (holes) refuse("an array that may have empty places");
      const item = shapeOf(checker.getTypeArguments(type)[0], inside);
      return matches && /^string\b/.test(item) ? refuse("an array that may be the match of a pattern") : listOf(item);
    }
    if (checker.isTupleType(type)) {
      if (type.target.elementFlags.some((flag) => flag !== ts.ElementFlags.Required)) refuse("an array of no fixed length");
      return `[${checker.getTypeArguments(type).map((t) => shapeOf(t, inside)).join(", ")}]`;
    }
    const declarations = type.symbol?.declarations ?? [];
    const name = type.symbol?.name;
    const isMapped = (type.objectFlags & ts.ObjectFlags.Mapped) !== 0;
    // `Argv`: `process.argv`, where the checker knows its type.
    if (!isMapped && !declarations.some(inProgram)) return { Date: "Date", Argv: "string[]" }[name] ?? refuse(`a ${name}`);
    if (declarations.some(ts.isSourceFile)) refuse("a module");
    if (odd !== undefined) refuse(`an object, where the program has \`${odd}\``);
    const cls = type.symbol?.valueDeclaration;
    if (cls !== undefined && ts.isClassLike(cls)) return classShape(type, cls, inside);
    const all = checker.getPropertiesOfType(type);
    const infos = checker.getIndexInfosOfType(type);
    if (infos.length === 1 && all.length === 0) {
      if (groups) refuse("an object that may be the groups of a match");
      return `{ [key: string]: ${shapeOf(infos[0].type, inside)} }`;
    }
    const own = declarations.find(ts.isObjectLiteralExpression);
    if (isMapped || infos.length > 0 || (all.length === 0 && own === undefined)) refuse(`a value of the type ${checker.typeToString(type)}`);
    if (all.some((p) => p.name.startsWith("__@"))) refuse("an object with a symbol");
    if (all.some((p) => (p.flags & (ts.SymbolFlags.Method | ts.SymbolFlags.Accessor)) !== 0)) refuse("an object with a function");
    const properties = new Map(all.map((p) => [p.name, p]));
    const each = orderOf(type, properties, own).map((key) => {
      const p = properties.get(key);
      const held = checker.getTypeOfSymbol(p);
      return written(p.name, shapeOf(isOptional(p) ? withoutUndefined(held) : held, inside), isOptional(p));
    });
    return each.length === 0 ? "{}" : `{ ${each.join(", ")} }`;
  };
  const withoutUndefined = (type) => {
    const isNullable = partsOf(type).some((t) => (t.flags & TypeFlags.Null) !== 0);
    return isNullable ? refuse("an object with a key that may be missing or null") : checker.getNonNullableType(type);
  };
  /** Every field in the order Node makes them: those of the parent, the
   * parameters of the constructor that are fields, then the declared ones. */
  const classShape = (type, cls, inside) => {
    const { classes, literals, read } = madeByProgram();
    const chain = [];
    for (let at = cls; at !== undefined && !chain.includes(at); at = parentOf(at)) {
      if (at === null) refuse(`an object of the class ${cls.name?.text}, whose parent is not a class of the program`);
      chain.unshift(at);
    }
    if (!ts.isClassDeclaration(cls) || cls.name === undefined) refuse("an object of a class without a name");
    const name = cls.name.text;
    if (classes.some((c) => c.parent === cls)) refuse(`an object of the class ${name} or of one below it`);
    if (read.has(type.symbol)) refuse(`an object of the class ${name}, which may be one JSON.parse made`);
    const like = classes.find((c) => c.node !== cls && !chain.includes(c.node) && checker.isTypeAssignableTo(typeAt(c.node), type));
    if (like !== undefined) refuse(`an object of the class ${name}, which may be one of the class ${like.node.name?.text ?? "without a name"}`);
    const fields = new Set();
    for (const at of chain) {
      for (const p of at.members.filter(ts.isConstructorDeclaration).filter((m) => m.body !== undefined).flatMap((m) => m.parameters)) {
        if (ts.isParameterPropertyDeclaration(p, p.parent)) fields.add(p.name.text);
      }
      for (const member of at.members) {
        const isStatic = hasModifier(member, ts.SyntaxKind.StaticKeyword);
        if (isStatic ? nameOf(member) === "name" : member.name !== undefined && ts.isComputedPropertyName(member.name) && nameOf(member) === undefined) {
          refuse(`an object of the class ${name}, which can say how it is shown`);
        }
        if (isStatic || !ts.isPropertyDeclaration(member) || ts.isPrivateIdentifier(member.name)) continue;
        if ([ts.SyntaxKind.DeclareKeyword, ts.SyntaxKind.AccessorKeyword].some((kind) => hasModifier(member, kind))) refuse(`an object of the class ${name} with a field that is not its own`);
        fields.add(nameOf(member));
      }
    }
    const members = checker.getPropertiesOfType(type).filter((p) => !isOptional(p)).map((p) => p.name);
    if (literals.some((literal) => members.every((key) => keysOf(literal).all.has(key)))) refuse(`an object of the class ${name}, which may be one written without it`);
    const each = [...fields].map((key) => written(key, shapeOf(checker.getTypeOfSymbol(checker.getPropertyOfType(type, key)), inside)));
    return each.length === 0 ? `${name} {}` : `${name} { ${each.join(", ")} }`;
  };

  /** Whether an `any` or `unknown` value is what `JSON.parse` or a function
   * of Node in `TEXTS` gave, or a part of it: no class, date or function of
   * the program is in it. `within`: only a part of `e` is asked for. What
   * stops the conversion anyway is not named twice. */
  const isFromOutside = (e, within = false) => {
    e = bare(e);
    const known = within ? outsideWithin : outside;
    if (!known.has(e)) {
      known.set(e, false); // one that needs itself
      known.set(e, comesFromOutside(e, within));
    }
    return known.get(e);
  };
  const [outside, outsideWithin] = [new Map(), new Map()];
  const comesFromOutside = (e, within) => {
    const isPlain = (x) => isFromOutside(x) || partsOf(typeAt(x)).every((t) => (t.flags & NOT_OBJECT) !== 0);
    /** Every value `fn` gives. */
    const givesPlain = (fn) => fn.body !== undefined && (ts.isBlock(fn.body) ? returnsOf(fn.body) : [fn.body]).every(isPlain);
    if (ts.isCallExpression(e) && LISTS.has(e.expression.getText())) return within && e.arguments.length === 1 && isFromOutside(e.arguments[0], true);
    if ((typeAt(e).flags & ANY) === 0) return false;
    if (ts.isAwaitExpression(e)) return isFromOutside(e.expression, within);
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
      if (decl !== undefined && inProgram(decl)) {
        if (decl.type === undefined) return givesPlain(decl);
        // `function first<T>(xs: T[]): T` gives a part of what it is given.
        return (checker.getTypeFromTypeNode(decl.type).flags & ANY) === 0 && e.arguments.every((arg) => isPlain(arg) || isFromOutside(arg, true));
      }
      if (!isAccess(callee)) return false;
      if (callee.expression.getText() === "JSON") return keyOf(callee) === "parse";
      // `text.trim()`, `rows.map((row) => row.name)`; `hash.digest()` gives bytes.
      return (keyOf(callee) !== "digest" || e.arguments.length > 0) && isFromOutside(callee.expression, true)
        && e.arguments.every((arg) => (ts.isArrowFunction(arg) || ts.isFunctionExpression(arg) ? givesPlain(arg) : !isFunction(typeAt(arg))));
    }
    const name = memberOf(e);
    if (name !== undefined) return name === STOPS || TEXTS.has(name) || (within && PARTS.has(name));
    // `rows[last]`: the name is not the one of a property.
    const named = ts.isPropertyAccessExpression(e) ? e.name : ts.isElementAccessExpression(e) && !ts.isStringLiteralLike(e.argumentExpression) ? undefined : e.argumentExpression ?? e;
    const decl = named && symbolOf(named)?.valueDeclaration;
    if (decl === undefined) return isAccess(e) && isFromOutside(e.expression, true);
    if (isHeld(decl)) return true;
    // `const [, , name] = process.argv`, `const { name } = JSON.parse(..)`
    let outer = decl;
    while (ts.isBindingElement(outer)) {
      if (outer.initializer !== undefined && !isPlain(outer.initializer)) return false;
      outer = outer.parent.parent;
    }
    return isDeclaredOutside(outer, within || outer !== decl);
  };
  const isDeclaredOutside = (decl, within) => {
    if (ts.isParameter(decl)) {
      // `lines.forEach((line) => ..)`, `rl.question(text, (answer) => ..)`
      const call = decl.parent.parent;
      return ts.isCallExpression(call) && isAccess(call.expression) && call.arguments.includes(decl.parent) && isFromOutside(call.expression.expression, true);
    }
    if (ts.isPropertyDeclaration(decl)) {
      return decl.type === undefined && decl.initializer !== undefined && !madeByProgram().later.has(decl) && isFromOutside(decl.initializer, within);
    }
    if (!ts.isVariableDeclaration(decl) || !ts.isVariableDeclarationList(decl.parent) || (decl.parent.flags & ts.NodeFlags.Const) === 0) return false;
    const { parent } = decl.parent;
    return ts.isForOfStatement(parent) ? isFromOutside(parent.expression, true) : decl.initializer !== undefined && isFromOutside(decl.initializer, within);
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
    if (!isFromOutside(e)) refuse(`a value of the type ${checker.typeToString(typeAt(e))}`);
    return madeByProgram().isMixed ? refuse("a value of the type any, where the program puts objects of its own into one") : "any";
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
