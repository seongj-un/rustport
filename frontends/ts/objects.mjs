// Interfaces with methods that the program uses objects of its classes as
// (issue #157), for extract.mjs: which classes, which functions keep such
// an object, and which uses Rust cannot follow.
//
// Everything is asked of the type checker. A class is one of the
// interface's because an object of it goes where the interface is
// expected, whether it says `implements` or not.

import { shortened } from "./syntax.mjs";

const AGAIN = "an object used again after it is handed over";
const HELD = "an object something else holds";
const OTHER_TYPE = "a value of another type";
const OTHER_USE = "used other than through its members";
/** Functions that take `any` and look at no field of it. */
const READS_NO_FIELD = new Set(["isArray", "hasOwnProperty", "getOwnPropertyNames"]);
/** How often `mentions` writes out one generic type with other arguments:
 * `interface Nest<T> { deeper?: Nest<Nest<T>> }` has no end. */
const MOST_TIMES = 8;
/** How many types `mentions` meets for one: `type Nest<T> = [T,
 * Nest<[T]>?]` has no end either. The most seen in a program is 5,768. */
const MOST_TYPES = 20_000;

export function classObjects({
  ts, checker, sources, bare, targetSymbol, namedSymbol, unchangeable, assignedBy, mutating, runsAtOnce, isItem, isProjectFile,
  relOf, spanOf, plainName,
}) {
  /** The interfaces with a method, by symbol. */
  const interfaces = new Map();
  for (const sf of sources) {
    for (const node of sf.statements) {
      if (ts.isInterfaceDeclaration(node)) addInterface(node);
    }
  }
  function addInterface(node) {
    const symbol = checker.getSymbolAtLocation(node.name);
    const type = checker.getDeclaredTypeOfSymbol(symbol);
    const members = new Map();
    for (const property of checker.getPropertiesOfType(type)) {
      members.set(property.name, { property, signature: methodSignature(property), changed: false });
    }
    if (![...members.values()].some((m) => m.signature)) return;
    interfaces.set(symbol, { name: node.name.text, node, type, members, classes: new Map(), literal: undefined, refusals: [], refused: undefined, lent: undefined });
  }

  /** The one signature of a method: `run(x: T): U` or `run: (x: T) => U`. */
  function methodSignature(property) {
    const decl = property.valueDeclaration;
    if (decl && ts.isMethodSignature(decl)) return decl;
    if (decl && ts.isPropertySignature(decl) && decl.type) {
      let type = decl.type;
      while (ts.isParenthesizedTypeNode(type)) type = type.type;
      if (ts.isFunctionTypeNode(type)) return type;
    }
    return undefined;
  }

  // ------------------------------------------------------------- types

  /** The members of a union without `null` and `undefined`. */
  function parts(type) {
    if (type === undefined) return [];
    const all = type.isUnion() ? type.types : [type];
    return all.filter((t) => !(t.flags & (ts.TypeFlags.Null | ts.TypeFlags.Undefined | ts.TypeFlags.Void)));
  }

  const NO_OBJECT = ts.TypeFlags.StringLike | ts.TypeFlags.NumberLike | ts.TypeFlags.BooleanLike | ts.TypeFlags.BigIntLike
    | ts.TypeFlags.ESSymbolLike | ts.TypeFlags.Never;

  const isParameter = (type) => (type.flags & ts.TypeFlags.TypeParameter) !== 0;

  const declared = (type) => (type.objectFlags & ts.ObjectFlags.Reference ? type.target : type);

  function interfaceOf(type) {
    if (!(type.flags & ts.TypeFlags.Object) || !(declared(type).objectFlags & ts.ObjectFlags.Interface)) return undefined;
    return interfaces.get(type.symbol);
  }

  /** `Shape` where `type` is a `T extends Shape`; both of `Shape & Named`. */
  const boundsIn = (type) => parts(type).filter(isParameter).flatMap((t) => parts(checker.getBaseConstraintOfType(t)))
    .flatMap((t) => (t.isIntersection() ? t.types : [t])).filter(interfaceOf);

  /** The declaration of the project class `type` is an object of. */
  function classOf(type) {
    if (type.isThisType) type = checker.getBaseConstraintOfType(type) ?? type;
    if (!(type.flags & ts.TypeFlags.Object) || !(declared(type).objectFlags & ts.ObjectFlags.Class)) return undefined;
    const decl = type.symbol?.valueDeclaration;
    return decl && ts.isClassDeclaration(decl) && isProjectFile(decl.getSourceFile()) ? decl : undefined;
  }

  /** The interfaces a value of `type` holds objects of, at any depth. */
  const mentioned = new Map();
  /** The types `mentions` did not follow to their end. */
  const cutShort = new Set();
  function mentions(type) {
    if (type === undefined || interfaces.size === 0) return new Set();
    if (mentioned.has(type)) return mentioned.get(type);
    const found = new Set();
    const seen = new Set();
    const times = new Map();
    const open = [type];
    while (open.length > 0) {
      let t = open.pop();
      if (t?.isThisType) t = checker.getBaseConstraintOfType(t);
      if (t === undefined || seen.has(t)) continue;
      seen.add(t);
      const own = interfaceOf(t);
      if (own) {
        found.add(own);
        continue;
      }
      // What was met by then is still looked at, and not into.
      if (seen.size + open.length > MOST_TYPES) {
        cutShort.add(type);
        continue;
      }
      if (t.isUnionOrIntersection()) open.push(...t.types);
      if (!(t.flags & ts.TypeFlags.Object)) continue;
      // What it is written out with, so that `MOST_TIMES` leaves out little:
      // `Model[K]` with `"z"` for `K` still names what it holds elsewhere.
      const reference = t.objectFlags & ts.ObjectFlags.Reference;
      const args = [...(t.aliasTypeArguments ?? []), ...(reference ? checker.getTypeArguments(t) : [])];
      open.push(...args);
      const decl = t.symbol?.declarations?.[0];
      // `Record<string, Sink>` too: the library writes the type, the
      // project what is in it.
      if (decl === undefined
        || !(isProjectFile(decl.getSourceFile()) || ts.isMappedTypeNode(decl) || ts.isTypeLiteralNode(decl))) continue;
      times.set(decl, (times.get(decl) ?? 0) + 1);
      // One without a name (`{ value: T }` of a function) does not say what
      // it is written out with.
      if (times.get(decl) > (args.length > 0 ? MOST_TIMES : 25 * MOST_TIMES)) {
        cutShort.add(type);
        continue;
      }
      for (const property of checker.getPropertiesOfType(t)) {
        if (!(property.flags & (ts.SymbolFlags.Method | ts.SymbolFlags.Prototype))) open.push(checker.getTypeOfSymbolAtLocation(property, decl));
      }
      for (const info of checker.getIndexInfosOfType(t)) open.push(info.type);
      for (const signature of checker.getSignaturesOfType(t, ts.SignatureKind.Call)) {
        open.push(checker.getReturnTypeOfSignature(signature));
        for (const p of signature.parameters) open.push(checker.getTypeOfSymbolAtLocation(p, p.valueDeclaration ?? decl));
      }
    }
    mentioned.set(type, found);
    return found;
  }

  /** The interfaces that a value of type `from` holds as another type where
   * `to` is expected, with those types: `Circle[]` as `Shape[]`. `seen`:
   * how deep the types were compared already, so that `P<A, A, A>` in
   * `P<.., .., ..>` is not compared again for each argument. */
  function lost(from, to, depth = 0, seen = new Map()) {
    if (from === to || depth > 8 || parts(from).every((t) => t.flags & NO_OBJECT)) return [];
    if (!seen.has(from)) seen.set(from, new Map());
    // Less deep than before: `depth` ends the comparison further down.
    if (seen.get(from).get(to) <= depth) return [];
    seen.get(from).set(to, depth);
    const reference = (t) => t.flags & ts.TypeFlags.Object && t.objectFlags & ts.ObjectFlags.Reference;
    const [a, b] = [parts(from), parts(to).filter((t) => !isParameter(t))];
    if (a.length === 1 && b.length === 1 && reference(a[0]) && reference(b[0]) && a[0].target === b[0].target) {
      const given = checker.getTypeArguments(a[0]);
      return checker.getTypeArguments(b[0]).flatMap((wanted, i) => {
        const own = parts(wanted).map(interfaceOf).find(Boolean);
        const same = own === undefined || parts(given[i]).every((t) => interfaceOf(t) === own);
        return same ? lost(given[i], wanted, depth + 1, seen) : [{ to: own, given: parts(given[i]) }];
      });
    }
    const held = mentions(from);
    return [...mentions(to)].filter((i) => !held.has(i)).map((i) => ({ to: i, given: [...held].map((h) => h.type) }));
  }

  // ------------------------------------------------------------ values

  /** Where each name is read or assigned, by the variable. */
  const uses = new Map();
  /** Objects of a class where an interface is expected. */
  const flows = [];
  /** Objects known by the interface already, where it is expected. */
  const passed = [];
  /** Objects known by the interface `from` where `to` is expected. */
  const widened = [];

  const refuse = (to, node, why) => to.refusals.push({ node, why });

  /** `e` gives a value of type `part` where `to` is expected, and no trait
   * object is made of it there. */
  function mixed(to, part, e) {
    refuse(to, e, OTHER_TYPE);
    const cls = classOf(part);
    if (cls && !to.classes.has(cls)) to.classes.set(cls, e);
    const from = interfaceOf(part);
    if (from && from !== to) widened.push({ from, to, e });
  }

  /** An object by two interfaces: neither trait can stand for it. */
  function followWidened() {
    for (let changed = true; changed;) {
      changed = false;
      for (const { from, to, e } of widened) {
        for (const cls of from.classes.keys()) {
          if (to.classes.has(cls)) continue;
          to.classes.set(cls, e);
          changed = true;
        }
      }
    }
    for (const { from, e } of widened) refuse(from, e, OTHER_USE);
  }

  /** The place a value is given to: past parentheses, `!`, the branches of
   * `a ? b : c` and the sides of `a ?? b` that give it on. */
  function placeOf(e) {
    let node = e;
    for (let p = node.parent; ; node = p, p = p.parent) {
      if (ts.isParenthesizedExpression(p) || ts.isNonNullExpression(p) || ts.isSatisfiesExpression(p)) continue;
      if (ts.isConditionalExpression(p) && p.condition !== node) continue;
      if (ts.isBinaryExpression(p) && [ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken].includes(p.operatorToken.kind)) continue;
      if (ts.isBinaryExpression(p) && p.right === node
        && [ts.SyntaxKind.AmpersandAmpersandToken, ts.SyntaxKind.CommaToken].includes(p.operatorToken.kind)) continue;
      return { node, parent: p };
    }
  }

  const givesOn = (e) => ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e) || ts.isSatisfiesExpression(e)
    || ts.isConditionalExpression(e) || (ts.isBinaryExpression(e) && [
      ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken, ts.SyntaxKind.AmpersandAmpersandToken, ts.SyntaxKind.CommaToken,
    ].includes(e.operatorToken.kind));

  const isLiteral = (e) => ts.isObjectLiteralExpression(e) || ts.isArrayLiteralExpression(e) || ts.isArrowFunction(e)
    || ts.isFunctionExpression(e) || ts.isClassExpression(e) || ts.isSpreadElement(e) || ts.isOmittedExpression(e);

  /** Whether `node` names a member or a declaration and is no value. */
  function onlyNames(node) {
    const p = node.parent;
    if (!ts.isIdentifier(node) && !ts.isPrivateIdentifier(node) && !ts.isStringLiteralLike(node) && !ts.isNumericLiteral(node)) return false;
    return (p.name === node && !ts.isShorthandPropertyAssignment(p)) || p.propertyName === node || p.label === node;
  }

  function visit(node) {
    if (ts.isTypeNode(node) || ts.isHeritageClause(node) || ts.isInterfaceDeclaration(node) || ts.isTypeAliasDeclaration(node)
      || ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return;
    if (ts.isExpression(node) && !onlyNames(node)) look(node);
    ts.forEachChild(node, visit);
  }

  /** `structuredClone(sink)`, `Object.assign(sink, ..)`: what a library
   * function does with a value of any type is not known. */
  function givenAsAny(e) {
    const { node, parent } = placeOf(e);
    if (!ts.isCallExpression(parent) && !ts.isNewExpression(parent)) return false;
    const decl = checker.getResolvedSignature(parent)?.declaration;
    const index = (parent.arguments ?? []).indexOf(node);
    if (index < 0 || !decl?.parameters || isProjectFile(decl.getSourceFile())) return false;
    const type = decl.parameters[Math.min(index, decl.parameters.length - 1)]?.type;
    return type !== undefined && ts.isTypeReferenceNode(type)
      && (decl.typeParameters ?? []).some((t) => t.symbol === checker.getSymbolAtLocation(type.typeName));
  }

  /** The interface a name or property is declared with, where a check of
   * the program's own (`isCircle(s): s is Circle`) left it another type. */
  function narrowedFrom(e, type) {
    const name = ts.isPropertyAccessExpression(e) ? e.name : e;
    const symbol = ts.isIdentifier(name) ? namedSymbol(name) : undefined;
    if (!symbol?.valueDeclaration || parts(type).length === 0) return undefined;
    const written = parts(checker.getTypeOfSymbolAtLocation(symbol, symbol.valueDeclaration));
    const other = parts(type).some((t) => t.flags & (ts.TypeFlags.Object | ts.TypeFlags.Intersection) && !written.includes(t));
    return other ? written.map(interfaceOf).find(Boolean) : undefined;
  }

  const isAny = (type) => (type.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown)) !== 0;

  /** The name of the function `f`; none of one that the program declares. */
  const libraryName = (f) => {
    if (isProjectFile(checker.getTypeAtLocation(f).getCallSignatures()[0]?.declaration?.getSourceFile())) return undefined;
    return ts.isPropertyAccessExpression(f) ? f.name.text : ts.isIdentifier(f) ? f.text : undefined;
  };

  const typeIn = (type, name, at) => {
    const property = checker.getPropertyOfType(type, name);
    return property ? checker.getTypeOfSymbolAtLocation(property, at) : type.getStringIndexType();
  };

  /** What `Object.assign(all, ..)` puts the parts of `given` in: the library
   * asks for a value of any type. */
  function assignedTo(given) {
    const { node, parent } = placeOf(given);
    if (!ts.isCallExpression(parent) || parent.arguments.indexOf(node) < 1 || libraryName(bare(parent.expression)) !== "assign") return undefined;
    return checker.getTypeAtLocation(parent.arguments[0]);
  }

  /** The type `e` is given to: of `b` in `Object.assign(all, { b })` that of
   * `all.b`. */
  function wantedOf(e) {
    const { node, parent: p } = placeOf(e);
    const isValue = (ts.isPropertyAssignment(p) && p.initializer === node) || ts.isShorthandPropertyAssignment(p);
    const into = isValue ? assignedTo(p.parent) : undefined;
    return (into && typeIn(into, plainName(p.name), e)) ?? checker.getContextualType(e);
  }

  /** `Object.assign(all, more)`, and `{ ...more }` there: what is in `more`
   * goes on. */
  function lookAssigned(e, type) {
    const { parent } = placeOf(e);
    const into = assignedTo(ts.isSpreadAssignment(parent) ? parent.parent : e);
    if (into === undefined) return;
    for (const property of checker.getPropertiesOfType(type)) {
      if (!(property.flags & ts.SymbolFlags.Method)) flow(e, checker.getTypeOfSymbolAtLocation(property, e), typeIn(into, property.name, e));
    }
    flow(e, type.getStringIndexType(), into.getStringIndexType());
  }

  /** Whether all that is in the value `e` may be read there: it is given as
   * `any` (`JSON.stringify(sinks)`, `const all: any = { sinks }`). */
  function givenWhole(e, wanted) {
    let { node, parent } = placeOf(e);
    if (ts.isSpreadElement(parent)) ({ node, parent } = placeOf(parent));
    if ((ts.isCallExpression(parent) || ts.isNewExpression(parent)) && parent.arguments?.includes(node)) {
      const callee = bare(parent.expression);
      // `hasOwnProperty.call(..)`, and not a function that is named `call`.
      const through = ts.isPropertyAccessExpression(callee) && callee.name.text === "call";
      const name = libraryName(through ? callee.expression : callee);
      if (READS_NO_FIELD.has(name)) return false;
      // The class says itself what is shown.
      if (name === "stringify" && checker.getPropertyOfType(checker.getTypeAtLocation(e), "toJSON")) return false;
      // Without its types `console` is `any` itself.
      if (name === "structuredClone" || isAny(checker.getTypeAtLocation(callee))) return true;
      const params = checker.getResolvedSignature(parent)?.declaration?.parameters ?? [];
      const p = params[Math.min(parent.arguments.indexOf(node), params.length - 1)];
      const type = p && checker.getTypeAtLocation(p);
      wanted = p?.dotDotDotToken ? type.getNumberIndexType() : type;
    }
    return wanted !== undefined && isAny(wanted);
  }

  /** Refuses the interfaces of the objects in `e` where all of it may be
   * read: JavaScript shows private fields too, and a trait has none. What is
   * in a literal is looked at with it: asking for the type of each literal
   * in another takes a power of their depth. */
  const whole = new Set();
  function refuseWhole(e, wanted) {
    const { parent } = placeOf(e);
    const literal = ts.isObjectLiteralExpression(e) || ts.isArrayLiteralExpression(e);
    const inside = whole.has(ts.isPropertyAssignment(parent) ? parent.parent : parent);
    if (!inside && !givenWhole(e, wanted)) return false;
    if (literal) whole.add(e);
    if (inside) return false;
    const type = checker.getTypeAtLocation(e);
    if (!(type.flags & (ts.TypeFlags.Object | ts.TypeFlags.UnionOrIntersection | ts.TypeFlags.TypeParameter))
      || type.getCallSignatures().length > 0) return false;
    const held = mentions(type);
    for (const own of held) refuse(own, e, OTHER_USE);
    return held.size > 0;
  }

  const isPromise = (type) => type?.symbol?.name === "Promise" && !isProjectFile(type.symbol.declarations?.[0]?.getSourceFile());
  /** What is waited for in a promise, which Rust has at once (issue #269). */
  const settled = (type) => (isPromise(type) ? checker.getTypeArguments(type)[0] ?? type : type);

  const isNothing = (type) => (type.flags & ts.TypeFlags.Void) !== 0;

  function look(e) {
    if (ts.isIdentifier(e)) {
      const symbol = namedSymbol(e);
      if (symbol !== undefined) {
        if (!uses.has(symbol)) uses.set(symbol, []);
        uses.get(symbol).push(e);
      }
    }
    // Of `await open()` the value that is waited for goes on (issue #269).
    if (givesOn(e) || ts.isAwaitExpression(placeOf(e).parent)) return;
    let wanted = wantedOf(e);
    const waits = isPromise(wanted);
    wanted = settled(wanted);
    // The names of `const { lines } = sink` ask for no type.
    const at = placeOf(e).parent;
    const unpacked = ts.isVariableDeclaration(at) && !ts.isIdentifier(at.name) && at.type === undefined;
    if (wanted !== undefined && (isNothing(wanted) || unpacked)) wanted = undefined;
    const target = parts(wanted).map(interfaceOf).find(Boolean);
    if (isLiteral(e)) {
      if (ts.isObjectLiteralExpression(e) && target) target.literal ??= e;
      if (ts.isObjectLiteralExpression(e) || ts.isArrayLiteralExpression(e)) {
        refuseWhole(e, wanted);
        lookBound(e);
      }
      if (ts.isSpreadElement(e)) lookSpread(e);
      if ((ts.isArrowFunction(e) || ts.isFunctionExpression(e)) && wanted) lookCalled(e, checker.getTypeAtLocation(e), wanted);
      return;
    }
    let type = checker.getTypeAtLocation(e);
    // `return open()` gives what `open` promises, in an `async` function and
    // in one that gives the promise on.
    if (target || waits) type = settled(type);
    lookAssigned(e, type);
    lookBound(e);
    // `s.name = "b"` of an `s: T`
    for (const bound of boundsIn(type)) isUse(e, interfaceOf(bound), undefined);
    const narrowed = narrowedFrom(e, type);
    if (narrowed) refuse(narrowed, e, OTHER_USE);
    if (target) {
      if (givenAsAny(e)) refuse(target, e, OTHER_USE);
      for (const part of parts(type)) {
        if (interfaceOf(part) === target) passed.push({ e, to: target });
        if (interfaceOf(part) === target || parts(wanted).includes(part) || part.flags & ts.TypeFlags.Never) continue;
        const cls = classOf(part);
        if (cls === undefined) mixed(target, part, e);
        else {
          if (!target.classes.has(cls)) target.classes.set(cls, e);
          flows.push({ e, cls, to: target });
        }
      }
      return;
    }
    const own = parts(type).map(interfaceOf).find(Boolean);
    if (own) {
      if (!isUse(e, own, wanted)) refuse(own, e, OTHER_USE);
    } else if (!refuseWhole(e, wanted) && wanted !== undefined) {
      refuseLost(e, type, wanted);
      lookCalled(e, type, wanted);
    }
  }

  function refuseLost(e, type, wanted) {
    for (const { to, given } of lost(type, wanted)) {
      if (given.length === 0) refuse(to, e, OTHER_TYPE);
      for (const part of given) mixed(to, part, e);
    }
  }

  /** A value of type `given` goes where `wanted` is expected and has no
   * expression of its own there: `e` stands for more than it. */
  function flow(e, given, wanted) {
    if (given === undefined || wanted === undefined) return;
    // `T`, or `T | undefined` as in `filter(Boolean)`: whatever is given. So
    // is what fits only the `T` of `T | Shape`.
    const named = parts(wanted).filter((t) => !isParameter(t));
    if (named.length < parts(wanted).length
      && (mentions(wanted).size === 0 || !parts(given).some((from) => named.some((to) => checker.isTypeAssignableTo(from, to))))) {
      bind(e, given, wanted);
      return;
    }
    if (isAny(wanted)) {
      for (const own of mentions(given)) refuse(own, e, OTHER_USE);
      return;
    }
    const target = parts(wanted).map(interfaceOf).find(Boolean);
    for (const part of parts(given)) {
      const own = interfaceOf(part);
      if (part.flags & (ts.TypeFlags.TypeParameter | ts.TypeFlags.Never) || (own && own === target)) continue;
      if (target) mixed(target, part, e);
      else if (own) refuse(own, e, OTHER_USE);
    }
    if (!target) refuseLost(e, given, wanted);
  }

  /** `[...circles]`, `draw(...circles)`: the elements go on. */
  function lookSpread(e) {
    const type = checker.getTypeAtLocation(e.expression);
    const isReference = type.flags & ts.TypeFlags.Object && type.objectFlags & ts.ObjectFlags.Reference;
    const given = type.getNumberIndexType() ?? (isReference ? checker.getTypeArguments(type)[0] : undefined);
    flow(e, given, checker.getContextualType(e));
    lookBound(e, () => given);
  }

  /** `circles.map(describe)`: what the function `e` is called with, which
   * is what the type `wanted` promises. */
  function lookCalled(e, type, wanted) {
    const promised = parts(wanted).flatMap((t) => t.getCallSignatures())[0];
    const own = type.getCallSignatures()[0];
    promised?.parameters.forEach((p, i) => {
      const given = checker.getTypeOfSymbolAtLocation(p, e);
      flow(e, given, isAny(type) ? type : own && paramType(own, i, e));
    });
    // `circles.map<Shape>(same)`: what a function that has a name gives. The
    // body of one that is written there is looked at itself.
    const asked = promised && checker.getReturnTypeOfSignature(promised);
    if (!own || isLiteral(e) || mentions(asked).size === 0) return;
    const gives = checker.getReturnTypeOfSignature(own);
    const same = isParameter(gives) ? promised.parameters[own.parameters.findIndex((_, i) => paramType(own, i, e) === gives)] : undefined;
    for (const part of parts(same ? checker.getTypeOfSymbolAtLocation(same, e) : gives)) {
      if (!parts(asked).includes(part)) flow(e, part, asked);
    }
  }

  /** `big(circle)` of `<T extends Shape>(s: T)`, or of `T[]`: it stays a
   * `Circle`, and the function knows it as a `Shape`. */
  function lookBound(e, typeOf = () => checker.getTypeAtLocation(e)) {
    const { node, parent } = placeOf(e);
    if (!ts.isCallExpression(parent) && !ts.isNewExpression(parent)) return;
    const index = (parent.arguments ?? []).indexOf(node);
    const list = index < 0 ? [] : (checker.getResolvedSignature(parent)?.declaration?.parameters ?? []).filter((p) => p.name.text !== "this");
    const p = list[Math.min(index, list.length - 1)];
    if (p === undefined || !isProjectFile(p.getSourceFile())) return;
    const type = checker.getTypeAtLocation(p);
    const asked = p.dotDotDotToken ? type.getNumberIndexType() : type;
    if (boundsIn(asked).length > 0) bind(e, typeOf(), asked);
    // `...x` of an `any` has no type of its elements.
    else if (boundsIn(asked?.getNumberIndexType()).length > 0) bind(e, typeOf()?.getNumberIndexType(), asked.getNumberIndexType());
  }

  function bind(e, given, asked) {
    for (const bound of boundsIn(asked)) {
      const own = interfaceOf(bound);
      for (const part of parts(given)) {
        if (isParameter(part) || interfaceOf(part) === own || !checker.isTypeAssignableTo(part, bound)) continue;
        const cls = classOf(part);
        if (cls === undefined) refuse(own, e, OTHER_TYPE);
        else if (!own.classes.has(cls)) own.classes.set(cls, e);
      }
    }
  }

  function paramType(signature, i, e) {
    const p = signature.parameters[Math.min(i, signature.parameters.length - 1)];
    const rest = p?.valueDeclaration && ts.isParameter(p.valueDeclaration) && p.valueDeclaration.dotDotDotToken;
    if (p === undefined || (i >= signature.parameters.length && !rest)) return undefined;
    const type = checker.getTypeOfSymbolAtLocation(p, e);
    return rest ? type.getNumberIndexType() : type;
  }

  /** Whether Rust can do with a trait object what the program does with
   * `e`, an object known by the interface `own` alone. */
  function isUse(e, own, wanted) {
    if (wanted !== undefined) return false;
    const { node, parent: p } = placeOf(e);
    if (ts.isPropertyAccessExpression(p)) {
      const member = own.members.get(p.name.text);
      if (member === undefined) return false;
      if (!member.signature) member.changed ||= mayChange(p);
      else {
        const called = placeOf(p);
        return ts.isCallExpression(called.parent) && called.parent.expression === called.node;
      }
      return true;
    }
    if (ts.isVariableDeclaration(p) && ts.isObjectBindingPattern(p.name)) {
      return p.name.elements.every((el) => {
        const member = own.members.get((el.propertyName ?? el.name).text);
        if (member === undefined || member.signature || el.dotDotDotToken) return false;
        member.changed ||= !unchangeable(checker.getTypeAtLocation(el.name));
        return true;
      });
    }
    if (ts.isBinaryExpression(p)) {
      return [
        ts.SyntaxKind.EqualsToken, ts.SyntaxKind.QuestionQuestionEqualsToken, ts.SyntaxKind.BarBarEqualsToken,
        ts.SyntaxKind.EqualsEqualsToken, ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsToken,
        ts.SyntaxKind.ExclamationEqualsEqualsToken, ts.SyntaxKind.AmpersandAmpersandToken, ts.SyntaxKind.CommaToken,
      ].includes(p.operatorToken.kind);
    }
    if (ts.isPrefixUnaryExpression(p)) return p.operator === ts.SyntaxKind.ExclamationToken;
    return ts.isVariableDeclaration(p) || ts.isPropertyDeclaration(p) || ts.isParameter(p) || ts.isBindingElement(p)
      || ts.isPropertyAssignment(p) || ts.isShorthandPropertyAssignment(p) || ts.isArrayLiteralExpression(p)
      || ts.isReturnStatement(p) || ts.isExpressionStatement(p) || (ts.isArrowFunction(p) && p.body === node)
      || ts.isConditionalExpression(p) || ts.isIfStatement(p) || ts.isWhileStatement(p) || ts.isDoStatement(p) || ts.isForStatement(p);
  }

  /** What is done with a member: the expression that starts at `access` and
   * goes on through members, elements and calls, and whether it calls
   * something that may change what it is called on. */
  function chainOf(access) {
    let top = access;
    let changes = false;
    for (let p = top.parent; ; top = p, p = p.parent) {
      const goesOn = (ts.isPropertyAccessExpression(p) || ts.isElementAccessExpression(p) || ts.isCallExpression(p)
        || ts.isParenthesizedExpression(p) || ts.isNonNullExpression(p)) && p.expression === top;
      if (!goesOn) break;
      if (!ts.isCallExpression(p)) continue;
      const callee = bare(p.expression);
      const from = checker.getResolvedSignature(p)?.declaration?.getSourceFile();
      changes ||= isProjectFile(from) || (ts.isPropertyAccessExpression(callee) && mutating.has(callee.name.text))
        || p.arguments.some((a) => checker.getTypeAtLocation(a).getCallSignatures().length > 0);
    }
    return { top, changes };
  }

  /** Whether the value `access` reads may be changed in place, or is
   * replaced, by this use of it. Errs towards yes. */
  function mayChange(access) {
    const { top, changes } = chainOf(access);
    return changes || isTarget(top) || !unchangeable(checker.getTypeAtLocation(top));
  }

  function isTarget(e) {
    for (let node = e, p = e.parent; p; node = p, p = p.parent) {
      if (ts.isDeleteExpression(p) || [...assignedBy(p)].some((t) => bare(t) === bare(e))) return true;
      // `[sink.name, x] = ..`
      const inPattern = ts.isArrayLiteralExpression(p) || ts.isObjectLiteralExpression(p) || ts.isPropertyAssignment(p)
        || ts.isSpreadElement(p) || ts.isSpreadAssignment(p) || ts.isParenthesizedExpression(p) || ts.isNonNullExpression(p)
        || (ts.isBinaryExpression(p) && p.operatorToken.kind === ts.SyntaxKind.EqualsToken && p.left === node);
      if (!inPattern) return false;
    }
    return false;
  }

  // ---------------------------------------- objects that are handed over

  const functionAround = (node) => ts.findAncestor(node.parent, (n) => ts.isFunctionLike(n) || ts.isSourceFile(n));

  /** Whether `use` runs only while `fn` does: in it, or in a callback of its
   * own that is called at once (`rows.map((r) => sink.write(r))`). */
  function runsWithin(use, fn) {
    let around = functionAround(use);
    while (around !== fn && !ts.isSourceFile(around) && runsAtOnce(around)) around = functionAround(around);
    return around === fn;
  }

  /** Why the object `e` gives cannot be put in an `Rc` there: something
   * else has it too, before or after; undefined when nothing does. */
  function heldElsewhere(e, depth = 0) {
    e = bare(e);
    if (depth > 8) return HELD;
    if (ts.isNewExpression(e)) return undefined;
    if (ts.isConditionalExpression(e)) return heldElsewhere(e.whenTrue, depth + 1) ?? heldElsewhere(e.whenFalse, depth + 1);
    if (ts.isCallExpression(e)) {
      const decl = checker.getResolvedSignature(e)?.declaration;
      return !decl?.body || !isProjectFile(decl.getSourceFile()) || decl.asteriskToken ? HELD : heldAfter(decl);
    }
    if (!ts.isIdentifier(e)) return HELD;
    const symbol = namedSymbol(e);
    const decl = symbol?.valueDeclaration;
    if (!decl || !ts.isVariableDeclaration(decl) || !ts.isIdentifier(decl.name) || !decl.initializer) return HELD;
    const before = heldElsewhere(decl.initializer, depth + 1);
    if (before) return before;
    // Once: not in a loop or a function the variable is outside of.
    const block = decl.parent.parent.parent;
    for (let n = e.parent; n !== block; n = n.parent) {
      if (n === undefined || ts.isFunctionLike(n) || ts.isIterationStatement(n, false) || ts.isSourceFile(n)) return AGAIN;
    }
    return uses.get(symbol).every((use) => use === e || isDoneBefore(use, e)) ? undefined : AGAIN;
  }

  /** The answer for what a function gives, worked out once. One that is
   * asked for meanwhile is of a function that calls itself. */
  const answers = new Map();
  let working = 0;
  function heldAfter(fn) {
    if (answers.has(fn)) return answers.get(fn);
    if (working === 100) return HELD;
    answers.set(fn, HELD);
    working += 1;
    const given = returnsOf(fn);
    let why = given.length === 0 ? HELD : undefined;
    for (const e of given) why ??= heldElsewhere(e);
    working -= 1;
    answers.set(fn, why);
    return why;
  }

  function returnsOf(fn) {
    if (!ts.isBlock(fn.body)) return [fn.body];
    const found = [];
    const visitReturn = (node) => {
      if (ts.isReturnStatement(node) && node.expression) found.push(node.expression);
      if (!ts.isFunctionLike(node) && !ts.isClassLike(node)) ts.forEachChild(node, visitReturn);
    };
    visitReturn(fn.body);
    return found;
  }

  /** Whether `use` is over when `e` is reached and keeps no part of the
   * object: `sink.open()`, `sink.name = "x"`, `log(sink.size)`. */
  function isDoneBefore(use, e) {
    if (use.getSourceFile() !== e.getSourceFile() || use.pos > e.pos || functionAround(use) !== functionAround(e)) return false;
    const { top } = chainOf(use);
    return top !== use && (isTarget(top) || unchangeable(checker.getTypeAtLocation(top)) || ts.isExpressionStatement(top.parent));
  }

  // --------------------------------------------- parameters that keep one

  /** For each parameter whose type is one of the interfaces: `kept`, the
   * function takes an `Rc` of its own, and then the parameters it is passed
   * to; `alone`, nothing else can reach the object during the call; and
   * `lent`, some call has nothing but a borrow to give. */
  const params = new Map();

  /** The parameter a call's argument is for. */
  function paramAt(call, argument) {
    const decl = checker.getResolvedSignature(call)?.declaration;
    const list = decl?.parameters?.filter((p) => !(ts.isIdentifier(p.name) && p.name.text === "this"));
    if (!list || !isProjectFile(decl.getSourceFile())) return undefined;
    const given = call.arguments ?? [];
    const index = given.indexOf(argument);
    if (index < 0 || given.slice(0, index).some(ts.isSpreadElement)) return undefined;
    return list[index]?.dotDotDotToken ? undefined : list[index];
  }

  /** `sink: Sink`, also with `?`, `| null` and `| undefined`: by its name,
   * so that Rust sees a trait object and not an alias of its `Rc`. */
  function namesInterface(typeNode) {
    if (typeNode === undefined) return false;
    if (ts.isParenthesizedTypeNode(typeNode)) return namesInterface(typeNode.type);
    if (ts.isUnionTypeNode(typeNode)) {
      const rest = typeNode.types.filter((t) => t.kind !== ts.SyntaxKind.UndefinedKeyword
        && !(ts.isLiteralTypeNode(t) && t.literal.kind === ts.SyntaxKind.NullKeyword));
      return rest.length === 1 && namesInterface(rest[0]);
    }
    return ts.isTypeReferenceNode(typeNode) && interfaces.has(targetSymbol(checker.getSymbolAtLocation(typeNode.typeName)));
  }

  function readParams(node) {
    if (ts.isFunctionLike(node) && node.parameters) {
      for (const p of node.parameters) {
        const own = parts(checker.getTypeAtLocation(p)).map(interfaceOf).find(Boolean);
        if (own) params.set(p, { kept: keepsAtOnce(node, p), passes: new Set(), alone: runsAlone(node, p), lent: false });
      }
    }
    ts.forEachChild(node, readParams);
  }

  function keepsAtOnce(fn, p) {
    return !ts.isIdentifier(p.name) || p.dotDotDotToken !== undefined || !namesInterface(p.type)
      || (ts.isConstructorDeclaration(fn) && ts.isParameterPropertyDeclaration(p, fn));
  }

  /** The name an expression starts at: `fs` of `fs.promises.stat()`. */
  function rootOf(e) {
    e = bare(e);
    while (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e) || ts.isCallExpression(e)) e = bare(e.expression);
    return e;
  }

  const isImported = (decl) => ts.isImportSpecifier(decl) || ts.isImportClause(decl) || ts.isNamespaceImport(decl);

  /** Whether `fn` runs no code of the program but the object's own: a
   * borrow of the object may then last for the whole call. The functions
   * the object is passed to are followed by `lendParams`. */
  function runsAlone(fn, p) {
    if (ts.isConstructorDeclaration(fn) || !ts.isIdentifier(p.name)) return false;
    const symbol = checker.getSymbolAtLocation(p.name);
    const isObject = (e) => ts.isIdentifier(bare(e)) && namedSymbol(bare(e)) === symbol;
    const inProject = (decl) => decl !== undefined && isProjectFile(decl.getSourceFile());
    /** `f()` of `const f: any`; `console` may have no type either. */
    const isUnknown = (callee) => checker.getTypeAtLocation(callee).flags & ts.TypeFlags.Any
      && !(ts.isIdentifier(rootOf(callee)) && !namedSymbol(rootOf(callee))?.declarations?.some((d) => inProject(d) && !isImported(d)));
    const runsMore = (node) => {
      if (ts.isTypeNode(node)) return false;
      if (ts.isCallExpression(node) || ts.isNewExpression(node) || ts.isTaggedTemplateExpression(node)) {
        const callee = bare(node.expression ?? node.tag);
        const own = ts.isPropertyAccessExpression(callee) && isObject(callee.expression);
        const given = (node.arguments ?? []).some((a) => isObject(a) && paramAt(node, a));
        const decl = checker.getResolvedSignature(node)?.declaration;
        if (!own && !given && (inProject(decl) || isUnknown(callee))) return true;
      } else if (ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node)) {
        const member = checker.getSymbolAtLocation(ts.isPropertyAccessExpression(node) ? node.name : node.argumentExpression);
        if (member?.flags & ts.SymbolFlags.Accessor && member.declarations.some(inProject)) return true;
      }
      if (ts.isExpression(node) && !onlyNames(node) && !ts.isArrowFunction(node) && !ts.isFunctionExpression(node)
        && !(ts.isCallExpression(node.parent) && node.parent.expression === node)) {
        // A function of the program that something else calls, and an object
        // whose `toString` or iterator runs without a call.
        const type = checker.getTypeAtLocation(node);
        if (type.getCallSignatures().some((s) => inProject(s.declaration))) return true;
        if ((ts.isTemplateSpan(node.parent) || ts.isSpreadElement(node.parent) || (ts.isForOfStatement(node.parent) && node.parent.expression === node))
          && parts(type).some(classOf)) return true;
      }
      return ts.forEachChild(node, runsMore) ?? false;
    };
    return !ts.forEachChild(fn, runsMore);
  }

  /** Decides which parameters borrow their object: `&mut dyn Sink` is a
   * borrow for the whole call, and one more of the same object by another
   * name stops the program. So a function that runs other code of the
   * program takes an `Rc`, unless some call has only a borrow to give. */
  function lendParams() {
    const each = (change) => {
      for (let changed = true; changed;) {
        changed = false;
        for (const facts of params.values()) {
          for (const p of facts.passes) changed = change(facts, params.get(p)) || changed;
        }
      }
    };
    each((from, to) => from.lent && to && !to.kept && !to.lent && (to.lent = true));
    each((from, to) => from.alone && !to?.alone && !(from.alone = false));
    for (const facts of params.values()) if (!facts.alone && !facts.lent) facts.kept = true;
    for (const { e, to } of passed) {
      const facts = params.get(paramOf(e));
      if (!facts || facts.kept || facts.alone) continue;
      const given = ts.isIdentifier(bare(e)) && params.get(namedSymbol(bare(e))?.valueDeclaration);
      if (!given?.lent) to.lent ??= e;
    }
  }

  /** The parameter the value `e` is given to. */
  function paramOf(e) {
    const { node, parent } = placeOf(e);
    return ts.isCallExpression(parent) || ts.isNewExpression(parent) ? paramAt(parent, node) : undefined;
  }

  function followParams() {
    const signatures = new Set();
    for (const own of interfaces.values()) {
      if (own.classes.size > 0) for (const { signature } of own.members.values()) signatures.add(signature);
    }
    for (const [p, facts] of params) {
      // A function type: what stands behind it is not known.
      if (!p.parent.body && !signatures.has(p.parent)) facts.kept = true;
      if (facts.kept) continue;
      const symbol = checker.getSymbolAtLocation(p.name);
      for (const use of uses.get(symbol) ?? []) {
        const { node, parent } = placeOf(use);
        if (!runsWithin(use, p.parent)) facts.kept = true;
        else if (ts.isPropertyAccessExpression(parent) || ts.isConditionalExpression(parent) || ts.isIfStatement(parent)
          || ts.isPrefixUnaryExpression(parent)
          || (ts.isBinaryExpression(parent) && ![ts.SyntaxKind.EqualsToken, ts.SyntaxKind.QuestionQuestionEqualsToken,
            ts.SyntaxKind.BarBarEqualsToken].includes(parent.operatorToken.kind))) continue;
        else if ((ts.isCallExpression(parent) || ts.isNewExpression(parent)) && paramAt(parent, node)) facts.passes.add(paramAt(parent, node));
        else facts.kept = true;
      }
    }
    // A trait's method and those that implement it take the object alike.
    for (const own of interfaces.values()) {
      for (const cls of own.classes.keys()) {
        for (const { property, signature } of own.members.values()) {
          const method = signature && methodOf(cls, property.name);
          if (!method) continue;
          signature.parameters.forEach((p, i) => {
            const other = method.parameters[i];
            if (!params.has(p) || !params.has(other)) return;
            params.get(p).passes.add(other);
            params.get(other).passes.add(p);
          });
        }
      }
    }
    for (let changed = true; changed;) {
      changed = false;
      for (const facts of params.values()) {
        if (facts.kept || ![...facts.passes].some((p) => params.get(p)?.kept ?? true)) continue;
        facts.kept = true;
        changed = true;
      }
    }
  }

  // ------------------------------------------------------------ classes

  /** The method `name` of a class; undefined for anything else. */
  function methodOf(cls, name) {
    const found = cls.members.filter((m) => ts.isMethodDeclaration(m) && m.body && !isStatic(m) && plainName(m.name) === name);
    return found.length === 1 ? found[0] : undefined;
  }

  const isStatic = (m) => (ts.getModifiers(m) ?? []).some((x) => x.kind === ts.SyntaxKind.StaticKeyword);

  /** A member as a reason shows it: to the checker `[Symbol.iterator]` is
   * `__@iterator@21`. */
  const shown = ({ name, valueDeclaration: decl }) => shortened(decl?.name ? plainName(decl.name) : name);

  /** Why objects of `cls` cannot be behind the trait of `own`. */
  function classRefusal(own, cls) {
    if (!isItem(cls) || cls.name === undefined) return "a class that is no item of its module";
    if (cls.typeParameters?.length) return "a class with type parameters";
    for (const { property, signature, changed } of own.members.values()) {
      const name = property.name;
      if (signature) {
        if (!methodOf(cls, name)) return `${shown(property)}() that is no method of ${shortened(cls.name.text)}`;
        continue;
      }
      const decl = checker.getPropertyOfType(checker.getDeclaredTypeOfSymbol(checker.getSymbolAtLocation(cls.name)), name)?.valueDeclaration;
      if (decl && ts.isGetAccessor(decl) && !changed && unchangeable(checker.getTypeAtLocation(decl))) continue;
      if (!decl || !(ts.isPropertyDeclaration(decl) || ts.isParameter(decl))) return `${shown(property)} that is no field of ${shortened(cls.name.text)}`;
    }
    return undefined;
  }

  /** Why no trait stands for `own`, and where in the project. */
  function interfaceRefusal(own) {
    const found = refusalOf(own);
    return found && !isProjectFile(found.node.getSourceFile()) ? { ...found, node: own.node } : found;
  }

  function refusalOf(own) {
    if (own.node.typeParameters?.length) return { node: own.node, why: "an interface with type parameters" };
    if (own.type.getCallSignatures().length > 0 || own.type.getConstructSignatures().length > 0 || checker.getIndexInfosOfType(own.type).length > 0) {
      return { node: own.node, why: "a call or index signature" };
    }
    if (own.literal) return { node: own.literal, why: "an object literal of the same interface" };
    for (const { property, signature } of own.members.values()) {
      const node = property.valueDeclaration ?? own.node;
      if (!property.name.isWellFormed()) return { node, why: "a member name with half a character" };
      const isMethod = (property.flags & ts.SymbolFlags.Method) !== 0;
      if (isMethod && (!signature || property.declarations.length > 1)) return { node, why: "a method with several signatures" };
      if (signature && property.flags & ts.SymbolFlags.Optional) return { node, why: "a method that may be missing" };
      if (signature?.typeParameters?.length) return { node, why: "a method with type parameters" };
    }
    for (const [cls, e] of own.classes) {
      const why = classRefusal(own, cls);
      if (why) return { node: e, why };
    }
    return own.refusals[0];
  }

  if (interfaces.size > 0) {
    for (const sf of sources) visit(sf);
    followWidened();
    for (const sf of sources) readParams(sf);
    followParams();
    for (const { e, to } of flows) {
      const why = heldElsewhere(e);
      if (!why) continue;
      const facts = params.get(paramOf(e));
      if (facts?.kept === false) facts.lent = true;
      else refuse(to, e, why);
    }
    lendParams();
    for (const own of interfaces.values()) {
      if (own.classes.size > 0) own.refused = interfaceRefusal(own);
    }
  }

  const used = (node) => {
    const own = interfaces.get(checker.getSymbolAtLocation(node.name));
    return own?.classes.size > 0 ? own : undefined;
  };

  const anyObjects = [...interfaces.values()].some((own) => own.classes.size > 0 && !own.refused);

  const isTrait = (type) => {
    const own = interfaceOf(type);
    return own !== undefined && own.classes.size > 0 && !own.refused;
  };

  return {
    /** What an interface is, where objects of classes are used as it:
     * `methods`, a signature by name (none when it is `refused`: where and
     * why), `changed`, the properties the program changes through it,
     * `lent`, a place where a function that runs other code borrows an
     * object with more than one name, and `classes`. */
    of(node) {
      const own = used(node);
      if (own === undefined) return undefined;
      const members = [...own.members.values()];
      const at = (node) => `${relOf(node.getSourceFile())}:${spanOf(node).line}`;
      return {
        methods: new Map(own.refused ? [] : members.filter((m) => m.signature).map((m) => [m.property.name, m.signature])),
        // The JSON is refused as a whole where half a character is in it.
        changed: members.filter((m) => !m.signature && m.changed && m.property.name.isWellFormed()).map((m) => m.property.name),
        classes: [...own.classes.keys()].filter((cls) => isItem(cls) && cls.name)
          .map((cls) => ({ name: cls.name.text, file: relOf(cls.getSourceFile()) })),
        refused: own.refused && { node: own.refused.node, why: own.refused.why, place: `${own.refused.why}, ${at(own.refused.node)}` },
        lent: own.lent && at(own.lent),
      };
    },
    /** Whether a parameter takes an `Rc` of the object. */
    kept: (param) => params.get(param)?.kept === true && parts(checker.getTypeAtLocation(param)).some(isTrait),
    /** Whether a value of `type` is an object of a class by its interface
     * (or `null` or `undefined`): the same one for whoever gets it. */
    isObject: (type) => parts(type).length > 0 && parts(type).every(isTrait),
    /** Whether a value of `type` holds an object of a class by an
     * interface: a second reading of it must give the same object. */
    holds: (type) => anyObjects && ([...mentions(type)].some((own) => own.classes.size > 0 && !own.refused) || cutShort.has(type)),
    /** The methods of classes a signature of an interface stands for. */
    *implementations() {
      for (const own of interfaces.values()) {
        if (own.classes.size === 0 || own.refused) continue;
        for (const { property, signature } of own.members.values()) {
          if (signature) yield { signature, methods: [...own.classes.keys()].map((cls) => methodOf(cls, property.name)) };
        }
      }
    },
  };
}
