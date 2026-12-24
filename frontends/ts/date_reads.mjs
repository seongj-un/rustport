// Whether a program reads any of its `Date` values (issue #236).
//
// `new Date(year, month, ...)` needs the local time zone, which the runtime
// does not have, but a date that is only made and put away has no effect on
// what the program does. `readsDates` answers false only when it knows of
// every date that it stays put away; for what it does not know, or cannot
// finish within `MAX_STEPS`, it answers true, which stops the conversion.
//
// The answer rests on the static types, so three things must hold:
// - Every expression whose type mentions a `Date` (itself, an element, a
//   property, a parameter or the result of a function, a type parameter
//   that may stand for one) stands in one of the places of `leavesAlone`.
// - A value goes only to a place that shows the same dates (`goes`): one of
//   the same type, or of a type whose members are of the same types. No
//   date hides behind `any`, `object` or `{ name: string }`.
// - A method runs on an object of its class: `this` stands only in a class
//   and only to take a member of it, and no method is a value.
//
// The checker answers "none" both for what a type does not have and for
// what it cannot tell (the properties of `Readonly<T>`, the signatures of
// `(() => void) | undefined`). Only the types of `EMPTY` hold nothing.

import ts from "typescript";

/** Array methods that hand elements to their callback, or take one, and do
 * nothing else with them. */
const ELEMENT_METHODS = new Set(["map", "forEach", "filter", "find", "some", "every", "push"]);
/** Work for one program: nodes and types looked at, a new type and each
 * property of a type counting `TYPE_STEPS` (the checker may have to make
 * them). Public programs of 2,500 lines take under 40,000. */
const MAX_STEPS = 100_000;
const TYPE_STEPS = 10;
/** Array and object literals inside one another: for each inner one the
 * checker works out from the outermost which type it goes to. */
const MAX_NESTED = 20;
/** Types that stand for another one, not known here. */
const OPEN = ts.TypeFlags.TypeParameter | ts.TypeFlags.IndexedAccess | ts.TypeFlags.Conditional | ts.TypeFlags.Substitution;
const ANY = ts.TypeFlags.Any | ts.TypeFlags.Unknown;
/** Types whose values are not functions and hold nothing. */
const PLAIN = ts.TypeFlags.StringLike | ts.TypeFlags.NumberLike | ts.TypeFlags.BigIntLike | ts.TypeFlags.BooleanLike
  | ts.TypeFlags.ESSymbolLike | ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void | ts.TypeFlags.Never
  | ts.TypeFlags.Index;
/** Types that name no date: what goes to them is compared on the way in. */
const EMPTY = PLAIN | ANY | ts.TypeFlags.NonPrimitive;
/** Names that reach around the types: values, prototypes and modules the
 * checker does not see. */
const AROUND = new Set(["arguments", "eval", "Function", "Reflect", "Proxy", "globalThis", "require", "createRequire"]);
const AROUND_MEMBERS = new Set(["prototype", "__proto__", "create", "setPrototypeOf", "defineProperty", "defineProperties", "createRequire"]);
const TOO_MUCH = Symbol("too much");

const isAccess = (e) => ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e);
const isLiteral = (e) => ts.isArrayLiteralExpression(e) || ts.isObjectLiteralExpression(e);
const isCast = (e) => ts.isAsExpression(e) || ts.isTypeAssertionExpression(e) || ts.isSatisfiesExpression(e);
const isWrapped = (e) => ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e);
const isStatic = (member) => (ts.getCombinedModifierFlags(member) & ts.ModifierFlags.Static) !== 0;
function inner(e) {
  while (isWrapped(e)) e = e.expression;
  return e;
}

/** Whether the files `sources` of the project, its declaration files
 * too, read a `Date` anywhere, in code that runs or not. `isOwnFile` tells
 * them from the libraries' (TypeScript's, Node's); `fsFunctionName` names
 * the `node:fs` function a call calls. */
export function readsDates({ checker, sources, isOwnFile, fsFunctionName }) {
  let steps = 0;
  const step = (n = 1) => {
    steps += n;
    if (steps > MAX_STEPS) throw TOO_MUCH;
  };
  const isLib = (decl) => !isOwnFile(decl.getSourceFile());
  /** Declared by the program alone. */
  const isOwn = (symbol) => symbol?.declarations?.length > 0 && !symbol.declarations.some(isLib);
  const typeOf = (node) => {
    step();
    return checker.getTypeAtLocation(node);
  };
  const isDate = (type) => type.symbol?.name === "Date" && type.symbol.declarations?.some(isLib) === true;
  const isList = (type) => checker.isArrayType(type) || checker.isTupleType(type);
  /** A class or an interface of the library: only its type arguments count. */
  const isLibraryType = (type) => ((type.target ?? type).objectFlags & ts.ObjectFlags.ClassOrInterface) !== 0 && !isOwn(type.symbol);
  /** The type `this` stands for any class made from this one; its members
   * are at least those of this one. */
  const plain = (type) => (type.isThisType ? checker.getBaseConstraintOfType(type) ?? type : type);
  /** The types a value of `type` may have, but for `undefined` and `null`. */
  const members = (type) => {
    const all = type.isUnion() ? type.types : [type];
    step(all.length);
    return all.filter((t) => (t.flags & (ts.TypeFlags.Undefined | ts.TypeFlags.Null)) === 0);
  };
  const calls = (type) => checker.getSignaturesOfType(type, ts.SignatureKind.Call);
  const constructs = (type) => checker.getSignaturesOfType(type, ts.SignatureKind.Construct);
  const typesOf = (signature) => signature.parameters.map((p) => checker.getTypeOfSymbol(p));
  const infos = (type) => checker.getIndexInfosOfType(type);
  /** Whether `type` stands for another one, not known here: also `Readonly<T>`
   * and `{ [K in keyof T]: T[K] }`, whose members nobody knows before `T`. */
  const isOpen = (type) => (type.flags & OPEN) !== 0 || ((type.flags & ts.TypeFlags.Object) !== 0
    && (type.objectFlags & ts.ObjectFlags.Mapped) !== 0 && checker.getPropertiesOfType(type).length === 0 && infos(type).length === 0);
  /** Whether a value of `type` may be a function, as far as the type tells. */
  const mayBeCalled = (type) => members(type).some((t) => isOpen(t) || calls(t).length > 0 || (t.symbol?.name === "Function" && isLibraryType(t)));
  /** Whether the type of a value says whether it is a function: `unknown`,
   * `object`, `{}` and `Function` do not. */
  const tells = (type) => (type.flags & PLAIN) !== 0 || calls(type).length > 0
    || ((type.flags & ts.TypeFlags.Object) !== 0 && !mayBeCalled(type)
      && checker.getPropertiesOfType(type).length + constructs(type).length + infos(type).length > 0);

  const parts = (type) => {
    if (type.isUnionOrIntersection()) return type.types;
    if (isList(type) || isLibraryType(type)) return type.target === undefined ? [] : checker.getTypeArguments(type);
    return [
      ...checker.getPropertiesOfType(type).map((p) => checker.getTypeOfSymbol(p)),
      ...[...calls(type), ...constructs(type)].flatMap((s) => [...typesOf(s), s.getReturnType()]),
      ...infos(type).map((i) => i.type),
    ];
  };
  const known = new Map();
  /** Whether `type` mentions a `Date` or an open type anywhere. */
  const mentions = (whole) => {
    if (known.has(whole)) return known.get(whole);
    const seen = new Set();
    const todo = [whole];
    while (todo.length > 0) {
      const type = todo.pop();
      if ((type.flags & EMPTY) !== 0 || seen.has(type) || known.get(type) === false) continue;
      seen.add(type);
      step(TYPE_STEPS);
      if (known.get(type) || isDate(type) || isOpen(type) || (!type.isUnionOrIntersection() && (type.flags & ts.TypeFlags.Object) === 0)) {
        known.set(whole, true);
        return true;
      }
      todo.push(...parts(type));
    }
    for (const type of seen) known.set(type, false);
    known.set(whole, false);
    return false;
  };

  /** Whether neither type has a date to hide. A function from a value
   * whose type does not say so may take anything, and be a method
   * (`any.print`). */
  const hasNone = (from, to) => !mentions(from) && !mentions(to) && (!mayBeCalled(to) || members(from).every(tells));
  /** Whether each type of `from` is one of `to`, or neither has a date. */
  const isSame = (from, to) => {
    if (from === to) return true;
    const places = new Set(members(to));
    return members(from).every((type) => (type.flags & PLAIN) !== 0 || places.has(type) || hasNone(type, to));
  };
  /** Not `(x): x is Named` (its caller takes the type for true), nor with
   * `this: Named` or `...xs`, which show less than they are given. */
  const isClear = (signature) => signature.thisParameter === undefined
    && !(signature.declaration?.type !== undefined && ts.isTypePredicateNode(signature.declaration.type))
    && !signature.parameters.some((p) => p.valueDeclaration?.dotDotDotToken !== undefined);
  /** Whether a function of the type `from` may be called as one of `to`,
   * whose result nobody takes when `dropped`. One with more parameters may
   * be given more than `to` says; one with fewer may hide that it has more,
   * unless it is the function itself (`isItself`), not one of its type. */
  const isSameCall = (from, to, isItself = false, dropped = false) => {
    if (from.length !== 1 || to.length !== 1) return false;
    const [f, t] = [from[0], to[0]];
    if (f.typeParameters !== undefined || !isClear(f) || !isClear(t)) return false;
    const given = typesOf(t);
    return f.parameters.length <= given.length && typesOf(f).every((type, i) => isSame(given[i], type))
      && (isItself || !given.slice(f.parameters.length).some(mentions))
      && (dropped || (t.typeParameters === undefined && isSame(f.getReturnType(), t.getReturnType())));
  };
  const isSameMember = (from, to) => {
    if (isSame(from, to)) return true;
    const [f, t] = [members(from), members(to)];
    return f.length === 1 && t.length === 1 && isSameCall(calls(f[0]), calls(t[0]));
  };
  const propertiesOf = (type) => {
    const properties = checker.getPropertiesOfType(type);
    step(TYPE_STEPS * properties.length);
    return new Map(properties.map((p) => [p.escapedName, checker.getTypeOfSymbol(p)]));
  };
  const isFixed = (type) => !checker.isTupleType(type) || type.target.elementFlags.every((f) => f === ts.ElementFlags.Required);
  /** Whether a place of the type `to` shows every date of a value of the
   * type `from`, neither a union: their members are of the same types. */
  const shows = (from, to, isItself) => {
    if (from === to || hasNone(from, to)) return true;
    if ((from.flags & to.flags & ts.TypeFlags.Object) === 0 || isDate(from) || isDate(to)) return false;
    if (isList(from) && isList(to) && isFixed(from) && isFixed(to)) {
      const [xs, ys] = [checker.getTypeArguments(from), checker.getTypeArguments(to)];
      if (checker.isTupleType(to)) return checker.isTupleType(from) && xs.length === ys.length && xs.every((x, i) => isSame(x, ys[i]));
      return xs.every((x) => isSame(x, ys[0]));
    }
    if ([from, to].some((t) => isList(t) || isLibraryType(t) || constructs(t).length > 0 || infos(t).length > 0)) return false;
    if ((calls(from).length > 0 || calls(to).length > 0) && !isSameCall(calls(from), calls(to), isItself)) return false;
    const [ps, qs] = [propertiesOf(from), propertiesOf(to)];
    return [...new Set([...ps.keys(), ...qs.keys()])].every((name) => {
      const [p, q] = [ps.get(name), qs.get(name)];
      return p !== undefined && q !== undefined ? isSameMember(p, q) : !mentions(p ?? q);
    });
  };
  const fits = (from, to, isItself = false) => isSame(from, to) || members(from).every((type) => (type.flags & PLAIN) !== 0
    || members(to).some((place) => type === place || shows(type, place, isItself)));
  /** Whether `e` is a function written there, or the name of one. */
  const isFunction = (e) => {
    if (ts.isArrowFunction(e) || ts.isFunctionExpression(e)) return true;
    const decl = ts.isIdentifier(e) ? checker.getSymbolAtLocation(e)?.valueDeclaration : undefined;
    if (decl === undefined || !ts.isVariableDeclaration(decl)) return decl !== undefined && ts.isFunctionDeclaration(decl);
    return decl.type === undefined && decl.initializer !== undefined && isFunction(inner(decl.initializer))
      && (ts.getCombinedNodeFlags(decl) & ts.NodeFlags.Const) !== 0;
  };

  /** What a value without a type is known to be, for `node:fs` has none
   * here: the text of a file, or an array made from it. */
  const madeOfText = (node) => {
    const e = inner(node);
    if (!ts.isCallExpression(e) || (typeOf(e).flags & ts.TypeFlags.Any) === 0) return undefined;
    if (fsFunctionName(e) === "readFileSync") return "text";
    if (!ts.isPropertyAccessExpression(e.expression)) return undefined;
    const name = e.expression.name.text;
    const whole = madeOfText(e.expression.expression);
    if (whole === "text" && (name === "toString" || name === "trim")) return "text";
    if (whole === "text" && name === "split") return "array";
    return whole === "array" && (name === "map" || name === "filter") && e.arguments.length === 1 ? "array" : undefined;
  };
  /** The elements of `readFileSync(..).split(..).map(callback)`. */
  const mapped = (node) => {
    const e = inner(node);
    if (!ts.isCallExpression(e) || !ts.isPropertyAccessExpression(e.expression) || e.expression.name.text !== "map"
      || madeOfText(e) !== "array") return undefined;
    const [callback, ...others] = calls(typeOf(e.arguments[0]));
    return callback === undefined || others.length > 0 || callback.typeParameters !== undefined || !isClear(callback)
      || typesOf(callback).some(mentions) ? undefined : callback.getReturnType();
  };

  /** Whether the literal `e` may go to a place of the type `to`, a part of
   * it at a time: a new value hides nothing but what is put in it. */
  const literalGoes = (e, to) => {
    const places = members(to).filter((type) => (type.flags & PLAIN) === 0);
    const [place] = places;
    if (places.length !== 1) return fits(typeOf(e), to);
    if (ts.isArrayLiteralExpression(e)) {
      if (!isFixed(place)) return !mentions(place) && !mentions(typeOf(e));
      const types = isList(place) ? checker.getTypeArguments(place) : [];
      return e.elements.every((element, i) => {
        if (ts.isOmittedExpression(element)) return true;
        const type = types[checker.isTupleType(place) ? i : 0] ?? place;
        return ts.isSpreadElement(element) ? !mentions(typeOf(element.expression)) && !mentions(type) : goes(element, type);
      });
    }
    const types = propertiesOf(place);
    // After `...some`, a member that `some` does not show may come from it.
    const last = e.properties.findLastIndex(ts.isSpreadAssignment);
    const given = new Set(e.properties.slice(last + 1).map((p) => p.symbol?.escapedName));
    return e.properties.every((p) => {
      step();
      if (ts.isSpreadAssignment(p)) {
        const from = typeOf(p.expression);
        const shown = propertiesOf(from);
        return (tells(from) || !mentions(place)) && [...shown].every(([name, type]) => (types.has(name) ? isSameMember(type, types.get(name)) : !mentions(type)))
          && [...types].every(([name, type]) => shown.has(name) || given.has(name) || !mentions(type));
      }
      const type = types.get(p.symbol.escapedName);
      if (ts.isPropertyAssignment(p)) return goes(p.initializer, type ?? place);
      const own = ts.isShorthandPropertyAssignment(p) ? typeOf(p.name) : checker.getTypeOfSymbol(p.symbol);
      return type === undefined ? !mentions(own) && !mentions(place) : isSameMember(own, type) || fits(own, type);
    });
  };
  /** Whether the value of `e` may go to a place of the type `to`. */
  const goes = (e, to) => {
    step();
    const from = inner(e);
    if (ts.isConditionalExpression(from)) return goes(from.whenTrue, to) && goes(from.whenFalse, to);
    if (isLiteral(from)) return literalGoes(from, to);
    const element = mapped(from);
    if (element !== undefined && mentions(element)) return checker.isArrayType(to) && isSame(element, checker.getTypeArguments(to)[0]);
    return fits(typeOf(from), to, isFunction(from));
  };

  /** The type a `return` of the function around `node` goes to. */
  const returned = (node) => {
    const fn = ts.findAncestor(node.parent, ts.isFunctionLike);
    const plainCall = fn !== undefined && fn.asteriskToken === undefined && (ts.getCombinedModifierFlags(fn) & ts.ModifierFlags.Async) === 0;
    return plainCall ? checker.getSignatureFromDeclaration(fn)?.getReturnType() : undefined;
  };
  const isElementMethod = (callee) => ts.isPropertyAccessExpression(callee) && ELEMENT_METHODS.has(callee.name.text)
    && isList(checker.getNonNullableType(typeOf(callee.expression))) && !isOwn(checker.getSymbolAtLocation(callee.name));
  /** One type of the program's own: no union, no type parameter, no `any`. */
  const isOne = (type) => {
    const all = members(plain(type));
    return all.length === 1 && !isOpen(all[0]) && (all[0].flags & ANY) === 0;
  };
  /** A call that runs a function of the program with the parameters the
   * checker sees. Of a union it sees the parameters of all at once, behind
   * a type parameter those of its bound. */
  const isKnownCall = (call) => {
    const signature = checker.getResolvedSignature(call);
    const callee = inner(call.expression);
    if (ts.isNewExpression(call) && signature !== undefined && signature.declaration === undefined) {
      // A class with no constructor of its own.
      return isOwn(typeOf(callee).symbol);
    }
    if (signature?.declaration === undefined || isLib(signature.declaration) || signature.thisParameter !== undefined
      || (signature.declaration.type !== undefined && ts.isTypePredicateNode(signature.declaration.type))) return false;
    if (callee.kind === ts.SyntaxKind.SuperKeyword) return true;
    return isOne(typeOf(callee)) && (!isAccess(callee) || callee.expression.kind === ts.SyntaxKind.SuperKeyword || isOne(typeOf(callee.expression)));
  };
  const argumentGoes = (call, argument) => {
    const to = ts.isSpreadElement(argument) ? undefined : checker.getContextualType(argument);
    if (to === undefined) return false;
    if (!isElementMethod(call.expression)) return isKnownCall(call) && goes(argument, to);
    if (call.expression.name.text === "push") return goes(argument, to);
    const from = calls(typeOf(argument));
    // `map` keeps the results, as what `map<Named>(..)` says they are.
    return argument === call.arguments[0] && isSameCall(from, calls(to), isFunction(inner(argument)), true)
      && (call.expression.name.text !== "map" || fits(from[0].getReturnType(), checker.getTypeArguments(typeOf(call))[0]));
  };
  /** The type of a pattern may be taken apart by it. */
  const comesApart = (pattern) => {
    const type = plain(typeOf(pattern));
    if (pattern.elements.some((e) => ts.isBindingElement(e) && e.dotDotDotToken !== undefined)) return false;
    if (ts.isArrayBindingPattern(pattern)) return isList(type);
    return !type.isUnion() && !isOpen(type) && pattern.elements.every((e) => {
      const name = e.propertyName ?? e.name;
      return ts.isIdentifier(name) && isOwn(checker.getPropertyOfType(type, name.text));
    });
  };

  /** The expression whose place decides over the value of `e`: around it
   * are only `(e)`, `e!`, `e as T` and `c ? e : other`, whose types
   * `goesWrong` compares. */
  const outermost = (e) => {
    while (isWrapped(e.parent) || isCast(e.parent) || (ts.isConditionalExpression(e.parent) && e.parent.condition !== e)) e = e.parent;
    return e;
  };
  /** The call of the function that `e` gives, `e(..)`. */
  const callOf = (e) => {
    const whole = outermost(e);
    return ts.isCallExpression(whole.parent) && whole.parent.expression === whole ? whole.parent : undefined;
  };
  /** Whether the place of the expression `node`, whose type mentions a
   * `Date`, leaves the date alone. Where the value goes is checked in
   * `goesWrong`. */
  const leavesAlone = (node) => {
    const e = outermost(node);
    const p = e.parent;
    if (ts.isExpressionStatement(p) || ts.isExportAssignment(p)) return true;
    if (ts.isVariableDeclaration(p) || ts.isPropertyDeclaration(p) || ts.isParameter(p) || ts.isBindingElement(p)) return p.initializer === e;
    if (ts.isReturnStatement(p) || (ts.isArrowFunction(p) && p.body === e)) return true;
    if (ts.isBinaryExpression(p)) return p.operatorToken.kind === ts.SyntaxKind.EqualsToken && !isLiteral(p.left);
    if (ts.isArrayLiteralExpression(p) || ts.isPropertyAssignment(p) || ts.isShorthandPropertyAssignment(p)) return true;
    if (ts.isForOfStatement(p)) {
      return p.expression === e && p.awaitModifier === undefined && ts.isVariableDeclarationList(p.initializer) && isList(typeOf(e));
    }
    if (ts.isCallExpression(p) || ts.isNewExpression(p)) {
      if (p.expression === e) return isKnownCall(p) || isElementMethod(p.expression);
      return argumentGoes(p, e) || mapped(p) !== undefined;
    }
    if (ts.isExpressionWithTypeArguments(p)) return ts.isHeritageClause(p.parent) && isOwn(typeOf(p).symbol);
    if (!isAccess(p) || p.expression !== e) return false;
    const type = checker.getNonNullableType(typeOf(e));
    if (ts.isElementAccessExpression(p)) return isList(type) && (typeOf(p.argumentExpression).flags & ts.TypeFlags.NumberLike) !== 0;
    if (isList(type)) return p.name.text === "length" || (callOf(p) !== undefined && isElementMethod(p));
    // What a type parameter stands for may have more than its bound says.
    if (!isOne(type) || !isOwn(checker.getSymbolAtLocation(p.name))) return false;
    return callOf(p) === undefined || isKnownCall(callOf(p));
  };

  /** Whether `e` names a class of the program: a variable of the type
   * `typeof Base` may hold a class with more members. */
  const isClassName = (e) => {
    let symbol = ts.isIdentifier(e) ? checker.getSymbolAtLocation(e) : undefined;
    if (symbol !== undefined && (symbol.flags & ts.SymbolFlags.Alias) !== 0) symbol = checker.getAliasedSymbol(symbol);
    return isOwn(symbol) && symbol.valueDeclaration !== undefined && ts.isClassDeclaration(symbol.valueDeclaration);
  };
  /** Whether the parent of a class shows other types for its members, or is
   * not known: its methods run on objects of the class. */
  const isHiddenByParent = (cls) => {
    const parent = cls.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword)?.types[0];
    if (parent === undefined) return false;
    const type = checker.getDeclaredTypeOfSymbol(cls.symbol);
    const base = typeOf(parent);
    if (!isClassName(inner(parent.expression)) || infos(base).length > 0) return mentions(type);
    const own = propertiesOf(type);
    return [...propertiesOf(base)].some(([name, inBase]) => !own.has(name) || !isSameMember(own.get(name), inBase));
  };
  /** Whether another expression around `node` compares the parts of it. */
  const isPartOfAnother = (node) => {
    while (isWrapped(node.parent)) node = node.parent;
    const p = node.parent;
    return isCast(p) || ts.isArrayLiteralExpression(p) || (ts.isPropertyAssignment(p) && p.initializer === node)
      || (ts.isConditionalExpression(p) && p.condition !== node);
  };
  /** Whether `node` hands a value to a place whose type hides a `Date`. */
  const goesWrong = (node) => {
    if (ts.isVariableDeclaration(node) || ts.isPropertyDeclaration(node) || ts.isParameter(node) || ts.isBindingElement(node)) {
      return node.initializer !== undefined && !goes(node.initializer, typeOf(node.name));
    }
    if (isCast(node)) return !goes(node.expression, checker.getTypeFromTypeNode(node.type));
    if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken) return !goes(node.right, typeOf(node.left));
    // `[row, named]` and `c ? row : named` have the wider type of the two.
    if (isLiteral(node) || ts.isConditionalExpression(node)) return !isPartOfAnother(node) && !goes(node, typeOf(node));
    if (ts.isReturnStatement(node) || ts.isArrowFunction(node)) {
      const value = ts.isReturnStatement(node) ? node.expression : ts.isBlock(node.body) ? undefined : node.body;
      if (value === undefined) return false;
      const to = returned(value);
      return to === undefined ? mentions(typeOf(value)) : !goes(value, to);
    }
    if (ts.isCallExpression(node) || ts.isNewExpression(node) || ts.isTaggedTemplateExpression(node)) {
      // `leavesAlone` has the arguments that mention a date; a callback
      // that does not say so may still be handed one.
      const takesDates = () => checker.getResolvedSignature(node)?.parameters.some((p) => mentions(checker.getTypeOfSymbol(p))) === true;
      if (ts.isTaggedTemplateExpression(node)) return takesDates();
      return (node.arguments ?? []).some((argument) => {
        if (ts.isSpreadElement(argument)) return takesDates();
        const to = checker.getContextualType(argument);
        return to !== undefined && mentions(to) && !argumentGoes(node, argument);
      });
    }
    if (ts.isClassLike(node)) return isHiddenByParent(node);
    return ts.isObjectBindingPattern(node) || ts.isArrayBindingPattern(node) ? mentions(typeOf(node)) && !comesApart(node) : false;
  };

  /** Names that are not the value of anything: declared, of a member, of an
   * import. The members' values are the expressions around them. */
  const isOnlyName = (node) => {
    const p = node.parent;
    return ts.isIdentifier(node) && ((p.name === node && !ts.isShorthandPropertyAssignment(p)) || p.propertyName === node
      || p.label === node || ts.isImportSpecifier(p) || ts.isExportSpecifier(p) || ts.isImportClause(p));
  };
  /** The type of the variable or the member `e` names, whatever the checker
   * narrows it to here: it does not see that a callback has put a date into
   * a variable that was `null`. */
  const declaredType = (e) => {
    if (ts.isElementAccessExpression(e)) {
      const list = checker.getNonNullableType(typeOf(e.expression));
      const at = typeOf(e.argumentExpression);
      if (checker.isArrayType(list)) return checker.getTypeArguments(list)[0];
      return checker.isTupleType(list) && at.isNumberLiteral() ? checker.getTypeArguments(list)[at.value] : list;
    }
    if (!ts.isIdentifier(e) && !ts.isPropertyAccessExpression(e)) return undefined;
    let symbol = ts.isShorthandPropertyAssignment(e.parent)
      ? checker.getShorthandAssignmentValueSymbol(e.parent) : checker.getSymbolAtLocation(ts.isIdentifier(e) ? e : e.name);
    if (symbol !== undefined && (symbol.flags & ts.SymbolFlags.Alias) !== 0) symbol = checker.getAliasedSymbol(symbol);
    return symbol && checker.getTypeOfSymbol(symbol);
  };
  /** Whether `node` is a `this` that takes a member of the class around it,
   * or a text or a number (`this.message`) of its parent in the library,
   * whose methods may give the object itself (`this.valueOf()`). */
  const isMemberOfThis = (node) => {
    if (!ts.isPropertyAccessExpression(node.parent)) return false;
    const symbol = checker.getSymbolAtLocation(node.parent.name);
    if (!isOwn(symbol) && (symbol === undefined || members(checker.getTypeOfSymbol(symbol)).some((t) => (t.flags & PLAIN) === 0))) return false;
    const holder = ts.findAncestor(node, (n) => ts.isSourceFile(n) || ts.isClassElement(n) || ts.isModuleBlock(n)
      || (ts.isFunctionLike(n) && !ts.isArrowFunction(n)));
    return ts.isClassElement(holder) && ts.isClassLike(holder.parent) && !ts.isClassStaticBlockDeclaration(holder) && !isStatic(holder);
  };
  /** Whether `call` is an array method given a callback alone: it calls it
   * without a `this`. */
  const callsWithoutThis = (call) => call.arguments.length === 1
    && (isElementMethod(call.expression) ? call.expression.name.text !== "push" : madeOfText(call) === "array");
  /** Whether only the presence of `e` counts: `if (o.log)`, `!o.log`. */
  const isAsked = (e) => {
    const p = e.parent;
    return (ts.isIfStatement(p) && p.expression === e) || (ts.isConditionalExpression(p) && p.condition === e) || ts.isPrefixUnaryExpression(p)
      || (ts.isBinaryExpression(p) && p.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken && p.left === e);
  };
  /** Whether `node` takes a function out of an object without calling it:
   * another object may call it, with itself as `this`. */
  const takesMethod = (node) => {
    if (ts.isBindingElement(node)) return ts.isObjectBindingPattern(node.parent) && mayBeCalled(typeOf(node.name));
    if (!isAccess(node) || callOf(node) !== undefined || isAsked(node) || !mayBeCalled(typeOf(node))) return false;
    // `this.value: T` is a field of the class, `items[0]: T` an element.
    if (calls(typeOf(node)).length === 0 && (ts.isPropertyAccessExpression(node) ? node.expression.kind === ts.SyntaxKind.ThisKeyword
      && !ts.isMethodDeclaration(checker.getSymbolAtLocation(node.name)?.valueDeclaration ?? node) : isList(typeOf(node.expression)))) return false;
    const p = node.parent;
    if (ts.isCallExpression(p) && p.expression !== node && callsWithoutThis(p)) return false;
    return !(ts.isBinaryExpression(p) && p.operatorToken.kind === ts.SyntaxKind.EqualsToken && p.left === node);
  };
  /** Whether an assignment takes a function out of an object by a pattern
   * (`({ show } = hooks)`), whose type does not name the object's. */
  const hasObjectPattern = (e) => {
    const target = ts.isBinaryExpression(e) ? inner(e.left) : inner(e);
    return ts.isObjectLiteralExpression(target)
      || (ts.isArrayLiteralExpression(target) && target.elements.some((part) => hasObjectPattern(ts.isSpreadElement(part) ? part.expression : part)));
  };
  /** Expressions whose type is not asked for: their values hold nothing,
   * or the expressions in them are looked at. A sum of 1,000 terms has
   * 1,000 of them inside one another. */
  const isSkipped = (node) => ts.isLiteralExpression(node) || ts.isTemplateExpression(node) || ts.isPrefixUnaryExpression(node)
    || ts.isPostfixUnaryExpression(node) || ts.isTypeOfExpression(node) || ts.isVoidExpression(node) || ts.isDeleteExpression(node)
    || isWrapped(node) || isCast(node) || ts.isOmittedExpression(node)
    || ((isLiteral(node) || ts.isConditionalExpression(node)) && isPartOfAnother(node))
    || (ts.isBinaryExpression(node) && node.operatorToken.kind !== ts.SyntaxKind.EqualsToken);

  let nested = 0;
  const reads = (node) => {
    step();
    // A type of the library with fields of the program's.
    if (ts.isInterfaceDeclaration(node)) return !isOwn(checker.getSymbolAtLocation(node.name));
    if (ts.isExpressionWithTypeArguments(node)) {
      // `implements` names types only; `f(..)<string>` is no type.
      if (!ts.isHeritageClause(node.parent)) return true;
      return node.parent.token === ts.SyntaxKind.ExtendsKeyword && reads(node.expression);
    }
    if (ts.isTypeNode(node) || ts.isTypeAliasDeclaration(node) || isOnlyName(node)) return false;
    // Values from outside the project, and the ways around the types.
    if (ts.isDecorator(node) || (ts.canHaveModifiers(node) && ts.getModifiers(node)?.some((m) => m.kind === ts.SyntaxKind.DeclareKeyword))) return true;
    // An overload shows its callers other types than the body has.
    if (ts.isFunctionLike(node) && node.body === undefined && !ts.isTypeElement(node)
      && (ts.getCombinedModifierFlags(node) & ts.ModifierFlags.Abstract) === 0) return true;
    if (ts.isIdentifier(node) && AROUND.has(node.text)) return true;
    if (ts.isPropertyAccessExpression(node) && AROUND_MEMBERS.has(node.name.text) && !isOwn(checker.getSymbolAtLocation(node.name))) return true;
    if (node.kind === ts.SyntaxKind.ImportKeyword && ts.isCallExpression(node.parent)) return true;
    if (node.kind === ts.SyntaxKind.ThisKeyword) return !isMemberOfThis(node);
    if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken && hasObjectPattern(node.left)) return true;
    if (ts.isForOfStatement(node) && !ts.isVariableDeclarationList(node.initializer) && hasObjectPattern(node.initializer)) return true;
    // `{ __proto__: plain }` lends the methods; `[key] = 1` in a class is a
    // field its type does not have.
    if (ts.isPropertyAssignment(node) && node.name.text === "__proto__") return true;
    if (ts.isPropertyDeclaration(node) && ts.isComputedPropertyName(node.name)) return true;
    // `console.log(Dated)` and a static method of the parent show them.
    if (ts.isPropertyDeclaration(node) && isStatic(node) && mentions(typeOf(node.name))) return true;
    if (takesMethod(node)) return true;
    if (ts.isExpression(node) && !isSkipped(node)) {
      const type = typeOf(node);
      const declared = declaredType(node);
      if (declared !== undefined && declared !== type && (mentions(declared) || mentions(type))) return true;
      const made = mapped(node);
      if ((mentions(type) || (made !== undefined && mentions(made))) && !leavesAlone(node)) return true;
    }
    if (isLiteral(node) && ++nested > MAX_NESTED) return true;
    const found = goesWrong(node) || ts.forEachChild(node, reads) === true;
    if (isLiteral(node)) nested--;
    return found;
  };
  /** What a declaration file may hold: anything else is a value from
   * outside the project. */
  const isTypesOnly = (source) => source.statements.every((s) => ts.isInterfaceDeclaration(s) || ts.isTypeAliasDeclaration(s)
    || ts.isImportDeclaration(s) || ts.isExportDeclaration(s) || ts.isEmptyStatement(s));
  try {
    return sources.some((source) => (source.isDeclarationFile && !isTypesOnly(source)) || ts.forEachChild(source, reads) === true);
  } catch (e) {
    if (e === TOO_MUCH) return true;
    throw e;
  }
}
