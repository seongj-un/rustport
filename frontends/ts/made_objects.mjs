// The objects a program makes, and the types their values get into (issue
// #268). `console.log` shows an object as it was made: a type tells its keys
// only where every value of the type is known. This follows each value from
// its own type to the types it is used as, and notes the types that get what
// nothing in the program shows: a value of the type `any`, an assertion, an
// object with more keys, a key written later.

import ts from "typescript";

import { libraryCalls } from "./library_calls.mjs";
import { bare, isAccess, keyOf } from "./syntax.mjs";

const { TypeFlags, SyntaxKind } = ts;
export const ANY = TypeFlags.Any | TypeFlags.Unknown;
/** Any object may be there. */
const OPEN = ANY | TypeFlags.NonPrimitive | TypeFlags.InstantiableNonPrimitive;
/** Functions that make objects Node shows in another way, or keys it does
 * not show. */
const MAKES_ODD = new Set(["create", "groupBy", "setPrototypeOf", "defineProperty", "defineProperties"]);
/** Methods that put values into an array, map or set. */
const GROWS = new Set(["push", "unshift", "splice", "fill", "set", "add"]);
/** What may be done with `new Array(3)` that leaves no empty places. */
const FILLS = new Set(["fill", "join", "keys", "length"]);
/** What gives the place of an item that is there. */
const FINDS = new Set(["indexOf", "lastIndexOf", "findIndex", "findLastIndex"]);
/** Stands for `any` among the types. */
const OPEN_VALUE = "any";
/** What puts the right side in, which may be the first value there. */
const SETS = new Set([SyntaxKind.EqualsToken, SyntaxKind.QuestionQuestionEqualsToken, SyntaxKind.BarBarEqualsToken]);
const EITHER = new Set([SyntaxKind.BarBarToken, SyntaxKind.QuestionQuestionToken]);
/** How far into two types their parts are compared. */
const MAX_INSIDE = 5;
/** How far into a type what it holds is looked for. */
const MAX_LEVELS = 12;

const isMapped = (type) => (type.objectFlags & ts.ObjectFlags.Mapped) !== 0;

/** `{ literals, classes, idOf, sourcesOf, writesTo, isUnsure, hasMore,
 * hasHoles, .. }` of the files `sources`. `memberOf(e)`: the member of a
 * module of Node that `e` is. */
export function madeObjects({ checker, sources, inProgram, symbolOf, memberOf }) {
  const typeAt = (node) => checker.getTypeAtLocation(node);
  const own = new Set(sources);
  const libraryCall = libraryCalls(checker, (file) => own.has(file));
  /** `this` in a class is a type parameter. */
  const real = (type) => (type.isTypeParameter() && type.isThisType ? checker.getBaseConstraintOfType(type) ?? type : type);
  const partsOf = (type) => (type.isUnion() ? type.types : [type]).map(real);
  const isObject = (type) => (type.flags & TypeFlags.Object) !== 0;
  const isOpen = (type) => (type.flags & OPEN) !== 0;
  const isList = (type) => checker.isArrayType(type) || checker.isTupleType(type);
  const isFunction = (type) => type.getCallSignatures().length > 0 || type.getConstructSignatures().length > 0;
  const isOwn = (type) => type.symbol?.declarations?.some(inProgram) ?? false;
  const isClass = (type) => type.symbol?.valueDeclaration !== undefined && ts.isClassLike(type.symbol.valueDeclaration);
  const argumentsOf = (type) => ((type.objectFlags & ts.ObjectFlags.Reference) !== 0 ? checker.getTypeArguments(type) : type.aliasTypeArguments ?? []);
  /** The instances of a generic type of the program are one. */
  const idOf = (type) => (isOwn(type) && !isMapped(type) ? type.symbol : type);
  /** The checker is slow on literals inside literals: do not ask it. */
  const isWritten = (e) => ts.isObjectLiteralExpression(e) || ts.isArrayLiteralExpression(e) || ts.isFunctionLike(e);
  const isSum = (e) => ts.isBinaryExpression(e) && e.operatorToken.kind === SyntaxKind.PlusToken;
  const hasSpread = (e) => ts.isObjectLiteralExpression(e) && e.properties.some(ts.isSpreadAssignment);
  const shortly = (node) => node.getText().replace(/\s+/g, " ").slice(0, 60);

  const made = { literals: [], classes: [], odd: undefined, groups: false };
  const unsure = new Set(); // ids: a value gets in that nothing shows
  const more = new Set(); // ids: an object with more keys gets in
  const holes = new Set(); // ids of arrays that may have empty places
  const grown = new Set(); // ids of arrays, maps and sets that values are put into
  const writes = []; // `{ type, key, isGone }`: `x.key = v`, `delete x.key`
  const openWrites = []; // the same on an `any`: the expression
  const copies = []; // `[task, patch]` of `Object.assign(task, patch)`
  const mapped = []; // `[xs, ys]` of `ys = xs.map(..)`
  const held = []; // `[item, list]`: items of the type are in a list of another type
  const instances = new Set(); // the types given to generic types and functions
  let isGeneric = false; // a value nobody knows gets the type `T`
  const known = new Set(); // ids of all that a value nobody knows gets into
  let isPassedOn = false; // an object of a type of its own gets into an `any`

  // ------------------------------------------------- from type to type

  const [into, near] = [new Map(), new Map()];
  const add = (map, key, value) => map.set(key, (map.get(key) ?? new Set()).add(value));
  const link = (from, to) => {
    if (from === to) return;
    add(into, to, from);
    add(near, to, from);
    add(near, from, to);
  };
  /** `(task as unknown as Counts)[k] = 1`: what gets into an `any` and what
   * comes out of one may be the same object. */
  const beside = (id) => {
    add(near, OPEN_VALUE, id);
    add(near, id, OPEN_VALUE);
  };
  const reach = (id, map) => {
    const found = new Set([id]);
    for (const one of found) for (const next of map.get(one) ?? []) found.add(next);
    return found;
  };

  /** A value nobody knows gets into `type`, and into all it holds. */
  const spoiled = new Set();
  const spoil = (type, level = 0) => {
    type = real(type);
    if (spoiled.has(type)) return;
    spoiled.add(type);
    if (level > MAX_LEVELS) made.odd ??= "a type of many levels";
    else if (type.isUnionOrIntersection()) type.types.forEach((t) => spoil(t, level));
    else if ((type.flags & TypeFlags.InstantiableNonPrimitive) !== 0 && isOwn(type)) isGeneric = true;
    if (!isObject(type) || level > MAX_LEVELS) return;
    known.add(idOf(type));
    beside(idOf(type));
    // JSON has lists, and none with empty places.
    if (!isList(type)) unsure.add(idOf(type));
    argumentsOf(type).forEach((t) => spoil(t, level + 1));
    if (level === 0) type.getCallSignatures().forEach((s) => spoil(s.getReturnType(), level + 1));
    if (isOwn(type)) checker.getPropertiesOfType(type).forEach((p) => spoil(checker.getTypeOfSymbol(p), level + 1));
    checker.getIndexInfosOfType(type).forEach((info) => spoil(info.type, level + 1));
  };

  /** The type of the parameter `i` of a function. */
  const parameter = ({ parameters }, i) => {
    const last = parameters.at(-1);
    if (i < parameters.length - 1 || last === undefined || !last.valueDeclaration?.dotDotDotToken) return parameters[i] && checker.getTypeOfSymbol(parameters[i]);
    const type = checker.getTypeOfSymbol(last);
    return checker.isArrayType(type) ? checker.getTypeArguments(type)[0] : undefined;
  };
  const met = new Map();
  /** Every value of the type `from` may be one of the type `to`. */
  const flow = (from, to, depth = 0) => {
    if (from === to || met.get(from)?.has(to)) return;
    add(met, from, to);
    const targets = partsOf(to);
    for (const a of partsOf(from)) {
      if (targets.includes(a) || (a.flags & TypeFlags.Never) !== 0) continue;
      if (isOpen(a)) spoil(to);
      else if (isObject(a) || (a.flags & TypeFlags.Intersection) !== 0) {
        if (targets.some(isOpen) && !isFunction(a)) {
          isPassedOn = true;
          beside(idOf(a));
        }
        const fits = isObject(a) ? targets.filter((t) => isObject(t) && checker.isTypeAssignableTo(a, t)) : [];
        // An assertion, a check, or `A & B`.
        if (fits.length === 0 && !targets.some((t) => (t.flags & ANY) !== 0)) {
          for (const t of targets) {
            if (!isList(t)) spoil(t);
            else if (isList(a)) join(a, t, depth + 1);
            else unsure.add(idOf(t));
          }
        }
        for (const b of fits) join(a, b, depth + 1);
      }
    }
  };
  const join = (a, b, depth) => {
    link(idOf(a), idOf(b));
    if (depth > MAX_INSIDE) return spoil(b);
    if (isFunction(b)) {
      for (const as of b.getCallSignatures()) {
        for (const own of a.getCallSignatures()) {
          own.parameters.forEach((_, i) => {
            const [given, taken] = [parameter(as, i), parameter(own, i)];
            if (given !== undefined && taken !== undefined) flow(given, taken, depth);
          });
          flow(own.getReturnType(), as.getReturnType(), depth);
        }
      }
      return;
    }
    const [given, taken] = [argumentsOf(a), argumentsOf(b)];
    const pass = (from, to) => {
      flow(from, to, depth);
      if (from !== to) held.push([from, b]);
    };
    if (isList(b)) {
      // The match of a pattern is a list of texts and more.
      if (!isList(a)) unsure.add(idOf(b));
      else if (taken.length > 0) given.forEach((t, i) => pass(t, taken[Math.min(i, taken.length - 1)]));
    } else if (a.target !== undefined && a.target === b.target && !isOwn(b)) given.forEach((t, i) => pass(t, taken[i]));
    else if (!isOwn(b) && !isMapped(b) && checker.getIndexInfosOfType(b).length === 0) {
      if (isClass(a)) unsure.add(idOf(b));
      // `ReadonlyMap<string, Task>`, `Iterable<Task>`
      for (const t of taken) {
        const fits = given.filter((from) => checker.isTypeAssignableTo(from, t));
        if (fits.length === 0) spoil(t);
        fits.forEach((from) => pass(from, t));
      }
    } else {
      const infos = checker.getIndexInfosOfType(b);
      if (a.symbol !== b.symbol || isMapped(b)) {
        const isRecord = !isOwn(a) && checker.getIndexInfosOfType(a).length > 0;
        // `rest` of `const { id, ...rest } = task` has the order of `task`.
        const isTold = isMapped(a) || isRecord || (isOwn(a) && a.symbol.declarations.some((d) => ts.isObjectLiteralExpression(d) || ts.isInterfaceDeclaration(d) || ts.isTypeLiteralNode(d)));
        if (isClass(a) || isClass(b) || !isTold) unsure.add(idOf(b));
        else if (infos.length === 0 && checker.getPropertiesOfType(a).some((p) => checker.getPropertyOfType(b, p.name) === undefined)) more.add(idOf(b));
      }
      for (const p of checker.getPropertiesOfType(a)) {
        const own = checker.getPropertyOfType(b, p.name);
        for (const to of own !== undefined ? [checker.getTypeOfSymbol(own)] : infos.map((info) => info.type)) flow(checker.getTypeOfSymbol(p), to, depth);
      }
      for (const info of checker.getIndexInfosOfType(a)) for (const to of infos) flow(info.type, to.type, depth);
    }
  };

  // ------------------------------------------------------ expressions

  /** `text.match(/a/g) ?? []`: with `g` a list of texts and no more. */
  const isGlobalMatch = (e) => {
    e = bare(e);
    if (ts.isBinaryExpression(e)) return isGlobalMatch(e.left);
    const [pattern] = ts.isCallExpression(e) && isAccess(bare(e.expression)) && keyOf(bare(e.expression)) === "match" ? e.arguments : [];
    return pattern !== undefined && ts.isRegularExpressionLiteral(pattern) && /g[a-z]*$/.test(pattern.text);
  };
  const wholes = new Map();
  const typeOfWhole = (node) => {
    if (!wholes.has(node)) wholes.set(node, typeAt(node));
    return wholes.get(node);
  };
  /** `[{ a: 1 }, y]`, `c ? { a: 1 } : y`: the type of the whole may be the
   * one of `{ a: 1 }` alone. What of it `node` gets into. */
  const joined = (node) => {
    const { parent } = node;
    if (ts.isArrayLiteralExpression(parent)) {
      const whole = parent.elements.length > 1 ? typeOfWhole(parent) : undefined;
      return whole !== undefined && checker.isArrayType(whole) ? checker.getTypeArguments(whole)[0] : undefined;
    }
    if (ts.isConditionalExpression(parent) ? parent.condition !== node : ts.isBinaryExpression(parent) && (EITHER.has(parent.operatorToken.kind)
      || (parent.operatorToken.kind === SyntaxKind.AmpersandAmpersandToken && parent.right === node))) return typeAt(parent);
    if ((ts.isBindingElement(parent) || ts.isParameter(parent)) && parent.initializer === node) return typeAt(parent.name);
    const fn = ts.isReturnStatement(parent) || ts.isYieldExpression(parent) ? ts.findAncestor(parent, ts.isFunctionLike) : ts.isArrowFunction(parent) && parent.body === node ? parent : undefined;
    const type = fn && checker.getSignatureFromDeclaration(fn)?.getReturnType();
    return type && (checker.getAwaitedType(type) ?? type);
  };
  /** The library functions that take a `Date`, or what one is made of. */
  const takesDate = (node) => {
    const { parent } = node;
    if (!ts.isCallExpression(parent) && !ts.isNewExpression(parent)) return false;
    const decl = checker.getResolvedSignature(parent)?.declaration;
    return decl !== undefined && !inProgram(decl) && decl.parameters.some((p) => p.type !== undefined && /\bDate\b/.test(p.type.getText()));
  };
  /** Whether the checker makes the type of a variable of what it is set to. */
  const isUntyped = (decl) => decl !== undefined && ts.isVariableDeclaration(decl) && decl.type === undefined
    && (decl.initializer === undefined || decl.initializer.kind === SyntaxKind.NullKeyword || (ts.isIdentifier(decl.initializer) && decl.initializer.text === "undefined")
      || (ts.isArrayLiteralExpression(decl.initializer) && decl.initializer.elements.length === 0)) && !ts.isForOfStatement(decl.parent.parent);
  const puts = new Map(); // such a variable -> the types of what is put in
  const putIn = (list, values) => {
    const symbol = ts.isIdentifier(list) ? symbolOf(list) : undefined;
    if (!isUntyped(symbol?.valueDeclaration)) return;
    for (const value of values) {
      const type = typeAt(value);
      for (const other of puts.get(symbol) ?? []) {
        if (checker.isTypeAssignableTo(type, other)) flow(type, other);
        if (checker.isTypeAssignableTo(other, type)) flow(other, type);
      }
      add(puts, symbol, type);
    }
  };
  /** What is a `declared` is used as a `type`, which may be one of its parts. */
  const becomes = (declared, type) => {
    const all = partsOf(declared);
    for (const part of partsOf(type)) if (isObject(part) && !all.includes(part)) flow(declared, part);
  };
  /** A name or a property whose type a check made another one. */
  const narrowed = (node, type) => {
    const symbol = ts.isIdentifier(node) ? symbolOf(node) : checker.getSymbolAtLocation(node);
    if (symbol === undefined || isUntyped(symbol.valueDeclaration)) return;
    const declared = checker.getTypeOfSymbol(symbol);
    if (declared !== type) becomes(declared, type);
  };
  /** `tasks.filter((t): t is Done => ..)`: what the function `node` is given
   * is a `Done` for the library too. */
  const visitCheck = (node, asked) => {
    for (const own of typeAt(node).getCallSignatures()) {
      const check = checker.getTypePredicateOfSignature(own);
      if (check?.type === undefined || check.parameterIndex === undefined) continue;
      const signatures = asked?.getCallSignatures() ?? [];
      for (const from of signatures.length > 0 ? signatures : [own]) {
        const given = parameter(from, check.parameterIndex);
        if (given !== undefined) becomes(given, check.type);
      }
    }
  };
  /** A name that is declared, or the one of a property. */
  const isName = (node) => ts.isIdentifier(node) && (node.parent.propertyName === node || (node.parent.name === node && !ts.isShorthandPropertyAssignment(node.parent)));
  /** `...input` and `...(due && { due })`: the checker names the type of the
   * literal around it for the value too, which is not one. */
  const isSpread = ({ parent }) => ts.isSpreadAssignment(parent)
    || ((ts.isParenthesizedExpression(parent) || ts.isConditionalExpression(parent) || ts.isBinaryExpression(parent)) && isSpread(parent));
  const visitValue = (node) => {
    if (isSum(node) || ts.isLiteralExpression(node) || isName(node)) return;
    const [asked, whole] = [isSpread(node) ? undefined : checker.getContextualType(node), joined(node)];
    if (ts.isCallExpression(node.parent) && node.parent.expression !== node && (ts.isFunctionLike(node) || !isWritten(node))) visitCheck(node, asked);
    if (isWritten(node) && !hasSpread(node)) {
      if (ts.isObjectLiteralExpression(node)) {
        for (const to of [asked, whole]) if (to !== undefined) for (const t of partsOf(to)) if (isObject(t) && isClass(t)) unsure.add(idOf(t));
      } else if (ts.isFunctionLike(node) && asked !== undefined) {
        // Also `(s) => { return { ok: true, id: s }; }` without a type: the
        // compiler lets it give more keys than are asked for.
        flow(typeAt(node), asked);
      }
      return;
    }
    const type = typeAt(node);
    if (ts.isIdentifier(node) || isAccess(node)) narrowed(node, type);
    for (const part of partsOf(type)) if (isObject(part) && argumentsOf(part).length > 0 && (isOwn(part) || part.aliasSymbol !== undefined)) argumentsOf(part).forEach((t) => instances.add(t));
    if (isGlobalMatch(node)) return;
    // `[...tasks, ...byId.values()]`
    if (ts.isSpreadElement(node.parent) && ts.isArrayLiteralExpression(node.parent.parent)) {
      const items = argumentsOf(typeOfWhole(node.parent.parent));
      for (const from of argumentsOf(type)) for (const to of items) if (checker.isTypeAssignableTo(from, to)) flow(from, to);
    }
    for (const to of [asked, whole]) {
      if (to === undefined) continue;
      if (partsOf(type).some(isOpen) && takesDate(node)) continue;
      // What the library is given as `any` is only read.
      const isRead = (to.flags & ANY) !== 0 && ts.isCallExpression(node.parent) && !isOwnCall(node.parent);
      if (!isRead) flow(type, to);
    }
  };
  /** `{ make() { return .. } }`: the method gets into what the type of the
   * object has under its name. */
  const visitMethod = (node) => {
    const name = ts.isComputedPropertyName(node.name) ? undefined : node.name.text;
    for (const type of partsOf(checker.getContextualType(node.parent) ?? checker.getVoidType()).filter(isObject)) {
      const own = name === undefined ? undefined : checker.getPropertyOfType(type, name);
      for (const to of own !== undefined ? [checker.getTypeOfSymbol(own)] : checker.getIndexInfosOfType(type).map((info) => info.type)) flow(typeAt(node), to);
    }
  };
  const isOwnCall = (call) => {
    if (memberOf(call.expression) !== undefined) return false; // `console.log(task)`
    const decl = checker.getResolvedSignature(call)?.declaration;
    return decl === undefined || inProgram(decl);
  };
  /** `Object.setPrototypeOf(this, NotFound.prototype)` in the constructor of
   * `NotFound` changes nothing. */
  const keepsPrototype = ([object, prototype]) => {
    const cls = object?.kind === SyntaxKind.ThisKeyword ? ts.findAncestor(object, ts.isClassLike) : undefined;
    return cls !== undefined && ["new.target.prototype", `${cls.name?.text}.prototype`].includes(prototype?.getText());
  };
  const visitCall = (node) => {
    const callee = bare(node.expression);
    const given = node.arguments ?? [];
    const signature = checker.getResolvedSignature(node);
    // `load<Task[]>("a.json")`
    const decl = signature?.declaration;
    if (decl !== undefined && inProgram(decl) && (decl.typeParameters !== undefined || decl.parent?.typeParameters !== undefined)) {
      for (const type of [signature.getReturnType(), ...signature.parameters.map((p) => checker.getTypeOfSymbol(p))]) instances.add(type);
    }
    // `JSON.parse(text).forEach((task: Task) => ..)`
    if ((typeAt(callee).flags & ANY) !== 0) for (const arg of given) for (const s of typeAt(arg).getCallSignatures()) s.parameters.forEach((p) => spoil(checker.getTypeOfSymbol(p)));
    if (ts.isIdentifier(callee)) {
      if (callee.text === "Proxy") made.odd ??= "Proxy";
      // `structuredClone(task)` gives an object without its class.
      if (callee.text === "structuredClone") given.forEach((arg) => spoil(typeAt(arg)));
      // `new Array(3)` has empty places until `.fill(..)` or `[...x]`.
      if (callee.text === "Array" && given.length === 1 && !ts.isSpreadElement(node.parent)
        && !(isAccess(node.parent) && FILLS.has(keyOf(node.parent)))) holes.add(idOf(typeAt(node))).add(idOf(checker.getContextualType(node) ?? typeAt(node)));
    }
    const { name: called, args: [target, ...others] } = libraryCall(node);
    if (called === "Object.assign") {
      for (const from of others) {
        const type = typeAt(from);
        copies.push([typeAt(target), type]);
        const isKnown = isObject(type) && checker.getIndexInfosOfType(type).length === 0;
        for (const key of isKnown ? checker.getPropertiesOfType(type).map((p) => p.name) : [undefined]) write(target, key, target);
      }
    }
    if (!isAccess(callee)) return;
    const [name, owner] = [keyOf(callee), bare(callee.expression)];
    const isOdd = owner.text === "Reflect" || (owner.text === "Object" && MAKES_ODD.has(name) && !(name === "setPrototypeOf" && keepsPrototype(given)));
    if (ts.isIdentifier(owner) && isOdd) made.odd ??= `${owner.text}.${name}`;
    const object = checker.getNonNullableType(typeAt(owner));
    if (name === "map" || name === "slice" || name === "concat") mapped.push([object, typeAt(node)]);
    if (!GROWS.has(name) || memberOf(callee) !== undefined) return;
    for (const part of partsOf(object)) if (isOpen(part)) openWrites.push(callee); else grown.add(idOf(part));
    if (name === "push" || name === "unshift") putIn(owner, given.filter((value) => !ts.isSpreadElement(value)));
  };

  // ----------------------------------------------------------- writes

  /** The texts a key in brackets may be, if they are known. */
  const textsAt = (key) => {
    const types = partsOf(typeAt(key));
    return types.every((type) => type.isStringLiteral() || type.isNumberLiteral()) ? types.map((type) => String(type.value)) : undefined;
  };
  /** `object.key = v` of the expression `target`. */
  const write = (object, key, target, isGone = false) => {
    for (const part of partsOf(checker.getNonNullableType(typeAt(object))).flatMap((t) => (t.isIntersection() ? t.types : [t]))) {
      // `function set<T>(object: T, ..)`: the caller has another type for it.
      if ((part.flags & TypeFlags.InstantiableNonPrimitive) !== 0) made.odd ??= shortly(target);
      else if (isOpen(part)) openWrites.push(target);
      else if (isObject(part)) writes.push({ type: part, key, isGone });
    }
  };
  /** Whether `xs[i] = value` leaves no empty place: `xs[0]`, `xs[xs.length]`,
   * an `i` that is below `xs.length` or was found in `xs`, a value made of
   * what stands there or right before it (`fib[i] = fib[i - 1] + 1`, but not
   * `(n[i] ?? 0) + 1`), or an `xs` that was made as long as it gets with
   * `fill`. Past the end of these the converted program stops. */
  const isInside = (target, value) => {
    const [list, key] = [target.expression.getText(), bare(target.argumentExpression)];
    if (key.getText() === "0" || key.getText() === `${list}.length` || value === undefined) return true;
    const read = /\?|\|\|/.test(value.getText()) ? "" : value.getText();
    if (read.includes(target.getText())) return true;
    const isNext = ts.isBinaryExpression(key) && key.operatorToken.kind === SyntaxKind.PlusToken && key.right.getText() === "1";
    if (read.includes(isNext ? `${list}[${key.left.getText()}]` : `${list}[${key.getText()} - 1]`)) return true;
    let root = bare(target.expression);
    while (isAccess(root)) root = bare(root.expression);
    const start = ts.isIdentifier(root) ? symbolOf(root)?.valueDeclaration : undefined;
    if (start !== undefined && ts.isVariableDeclaration(start) && (ts.getCombinedNodeFlags(start) & ts.NodeFlags.Const) !== 0 && /\bArray\b.*\.fill\(/s.test(start.initializer?.getText())) return true;
    const decl = ts.isIdentifier(key) ? symbolOf(key)?.valueDeclaration : undefined;
    const first = decl !== undefined && ts.isVariableDeclaration(decl) && decl.initializer !== undefined ? bare(decl.initializer) : undefined;
    if (first === undefined) return false;
    const callee = ts.isCallExpression(first) ? bare(first.expression) : undefined;
    if (callee !== undefined && isAccess(callee) && FINDS.has(keyOf(callee)) && callee.expression.getText() === list) return (ts.getCombinedNodeFlags(decl) & ts.NodeFlags.Const) !== 0;
    const loop = decl.parent.parent;
    const test = ts.isForStatement(loop) ? loop.condition : undefined;
    return test !== undefined && ts.isBinaryExpression(test) && test.operatorToken.kind === SyntaxKind.LessThanToken
      && test.left.getText() === key.text && test.right.getText() === `${list}.length`;
  };
  /** `value`: what `target` is set to; `undefined` for `x.n += 1`, `x.n++`. */
  const assigned = (target, value) => {
    target = bare(target);
    if (ts.isArrayLiteralExpression(target)) return target.elements.forEach((e) => assigned(ts.isSpreadElement(e) ? e.expression : e, value));
    if (ts.isObjectLiteralExpression(target)) {
      return target.properties.forEach((p) => {
        const inner = ts.isPropertyAssignment(p) ? p.initializer : ts.isSpreadAssignment(p) ? p.expression : undefined;
        if (inner !== undefined) assigned(inner, value);
      });
    }
    if (ts.isBinaryExpression(target) && target.operatorToken.kind === SyntaxKind.EqualsToken) return assigned(target.left, value);
    if (!isAccess(target)) return undefined;
    const member = memberOf(target);
    // `util.inspect.defaultOptions.depth = null`; `process.exitCode = 1`
    if (member !== undefined || memberOf(target.expression) !== undefined) {
      if (/\butil\b|inspect/.test(member ?? memberOf(target.expression))) made.odd ??= shortly(target);
      return undefined;
    }
    const lists = partsOf(checker.getNonNullableType(typeAt(target.expression))).filter(isList);
    if (lists.length > 0) {
      const isSafe = keyOf(target) === "length" ? value?.getText() === "0" : ts.isElementAccessExpression(target) && isInside(target, value);
      if (!isSafe) lists.forEach((list) => holes.add(idOf(list)));
      lists.forEach((list) => grown.add(idOf(list)));
      if (ts.isElementAccessExpression(target) && value !== undefined) putIn(target.expression, [value]);
      return undefined;
    }
    for (const key of keyOf(target) !== undefined ? [keyOf(target)] : textsAt(target.argumentExpression) ?? [undefined]) write(target.expression, key, target);
    return undefined;
  };

  /** Whether `node` is only read a part of, or copied. */
  const isTaken = (node) => {
    let { parent } = node;
    for (; bare(parent) === bare(node); parent = parent.parent) node = parent;
    return (isAccess(parent) && parent.expression === node) || ts.isSpreadElement(parent) || ts.isSpreadAssignment(parent);
  };
  const isMatch = (type) => partsOf(type).some((t) => t.symbol?.name === "RegExpMatchArray" || t.symbol?.name === "RegExpExecArray");
  /** The class `cls` extends: `undefined` for none, `null` for one that is
   * not a class of the program. */
  const parentOf = (cls) => {
    const parent = cls.heritageClauses?.find((h) => h.token === SyntaxKind.ExtendsKeyword)?.types[0]?.expression;
    if (parent === undefined) return undefined;
    let symbol = ts.isIdentifier(parent) ? symbolOf(parent) : undefined;
    if (symbol !== undefined && (symbol.flags & ts.SymbolFlags.Alias) !== 0) symbol = checker.getAliasedSymbol(symbol);
    const decl = symbol?.valueDeclaration;
    return decl !== undefined && ts.isClassDeclaration(decl) && inProgram(decl) ? decl : null;
  };
  /** `this.info()` in a class may be the `info` of a class below it: what
   * that one is, the one of the parent may be too. */
  const visitBelow = (cls) => {
    const type = typeAt(cls);
    const [base] = checker.getBaseTypes(type);
    if (base?.symbol === undefined) return;
    const isWrittenHere = (p) => p.declarations?.some((d) => d.parent === cls || d.parent.parent === cls) ?? false;
    for (const [own, above] of [[type, base], [type, base].map((t) => checker.getTypeOfSymbol(t.symbol))]) {
      for (const p of checker.getPropertiesOfType(own).filter(isWrittenHere)) {
        const other = checker.getPropertyOfType(above, p.name);
        if (other !== undefined) flow(checker.getTypeOfSymbol(p), checker.getTypeOfSymbol(other));
      }
    }
  };
  const visit = (node) => {
    if (ts.isTypeNode(node) && !ts.isExpressionWithTypeArguments(node)) return;
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return;
    if (ts.isObjectLiteralExpression(node)) made.literals.push(node);
    if (ts.isClassLike(node)) {
      made.classes.push({ node, parent: parentOf(node) });
      if (made.classes.at(-1).parent) visitBelow(node);
    }
    if (ts.isExpression(node)) visitValue(node);
    if (ts.isMethodDeclaration(node) && ts.isObjectLiteralExpression(node.parent)) visitMethod(node);
    if (ts.isCallExpression(node) || ts.isNewExpression(node)) visitCall(node);
    if ((ts.isAsExpression(node) || ts.isTypeAssertionExpression(node)) && !ts.isConstTypeReference(node.type)) flow(typeAt(node.expression), typeAt(node));
    if (ts.isBinaryExpression(node) && node.operatorToken.kind >= SyntaxKind.FirstAssignment && node.operatorToken.kind <= SyntaxKind.LastAssignment) {
      assigned(node.left, SETS.has(node.operatorToken.kind) ? node.right : undefined);
    }
    if ((ts.isPrefixUnaryExpression(node) || ts.isPostfixUnaryExpression(node)) && (node.operator === SyntaxKind.PlusPlusToken || node.operator === SyntaxKind.MinusMinusToken)) assigned(node.operand, undefined);
    if (ts.isForOfStatement(node) && !ts.isVariableDeclarationList(node.initializer)) assigned(node.initializer, node.expression);
    if (ts.isDeleteExpression(node) && isAccess(bare(node.expression))) {
      const from = bare(node.expression);
      const lists = partsOf(checker.getNonNullableType(typeAt(from.expression))).filter(isList);
      lists.forEach((list) => holes.add(idOf(list)));
      if (lists.length === 0) write(from.expression, keyOf(from), from, true);
    }
    if (ts.isOmittedExpression(node) && ts.isArrayLiteralExpression(node.parent)) holes.add(idOf(typeAt(node.parent)));
    if (isAccess(node) ? keyOf(node) === "groups" && isMatch(typeAt(node.expression)) && !isTaken(node)
      : ts.isBindingElement(node) && (node.propertyName ?? node.name).getText() === "groups") made.groups = true;
    ts.forEachChild(node, visit);
  };
  sources.forEach(visit);
  // `const all: Task[] = drafts` and `all.push(task)`: `drafts` has it too.
  for (const [item, list] of held) if (grown.has(idOf(list))) spoil(item);
  // A value nobody knows is a `T`: every type that a `T` is may get one.
  if (isGeneric) instances.forEach((type) => spoil(type));
  for (let before = -1; before !== holes.size;) {
    before = holes.size;
    for (const [from, to] of mapped) if ([...reach(idOf(from), into)].some((id) => holes.has(id))) holes.add(idOf(to));
  }

  const isIn = (found) => (type) => [...reach(idOf(type), into)].some((id) => found.has(id));
  for (const [to, from] of copies) {
    if (isIn(unsure)(from) || isIn(more)(from)) for (const part of partsOf(to)) writes.push({ type: part, key: undefined, isGone: false });
  }
  return {
    ...made, idOf, isMapped, openWrites, isPassedOn,
    /** `const tasks: Task[] = data.tasks` and `tasks.push(task)`. */
    isKnownChanged: [...grown].some((id) => known.has(id)) || writes.some(({ type }) => known.has(idOf(type))),
    isUnsure: isIn(unsure), hasMore: isIn(more), hasHoles: isIn(holes),
    /** What is written to a key of an object that may be of `type`. */
    writesTo: (type) => {
      const ids = reach(idOf(type), near);
      return writes.filter((w) => ids.has(idOf(w.type)));
    },
  };
}
