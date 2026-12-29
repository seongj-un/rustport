// Whether a program could show a key that a type does not declare (issue
// #189). JavaScript keeps every key of an object JSON.parse read; the Rust
// struct has only the declared ones. A program that reads `pkg.name` never
// sees the difference, one that prints the object or lists its keys does.
//
// The answer is per type, not per value: a type is `shown` when a value of
// it may reach a place that sees all keys (JSON.stringify, Object.keys,
// for..in, console.log of the object, anything that takes `any` or
// `unknown`), and so is every type whose values may become a shown type
// (`{ ...config }`, an assignment to another type). Where the types do not
// say what a value is (a type parameter), every type counts as shown. A use
// that is not known counts as one that shows the value (issue #222): then a
// key that would be lost ends the program with a message.

import { libraryCalls } from "./library_calls.mjs";
import { keyOf as keyRead } from "./syntax.mjs";

/** Bounds after which the answer is "every type is shown": the steps of the
 * whole walk, the object types in one value, and how deep a value is
 * compared with another type. `interface Grows<T> { next?: Grows<T[]> }`
 * holds a new type at every depth, without end. */
const MAX_STEPS = 500_000;
const MAX_TYPES = 2_000;
const MAX_DEPTH = 100;
/** How deep in a type `any` or `object` is looked for. */
const MAX_LOOSE_DEPTH = 8;
/** How many types inside one another `isAnyJson` looks at: `type G<T> = string
 * | { [k: string]: G<T[]> }` has another one at every depth. */
const MAX_JSON_TYPES = 200;
/** How many names of fields are told apart; past it any field may be meant. */
const MAX_FIELDS = 64;

/** Calls that take `any` (or give another type back) and show no key. */
const QUIET = new Set([
  "Array.isArray", "Boolean", "Number", "String",
  "Object.freeze", "Object.is", "Object.isFrozen", "Object.isSealed", "Object.seal",
]);
/** Calls that list the keys of their first argument, not of what is in it. */
const LISTS = new Set([
  "Object.entries", "Object.getOwnPropertyNames", "Object.hasOwn", "Object.keys", "Object.values",
]);
/** Functions of `Object` that show no key either, by what their types say:
 * they take or give back the value, or what is in a list. Any other one, and
 * one not listed here, shows the value. */
const TYPED = new Set(["Object.defineProperties", "Object.defineProperty", "Object.fromEntries", "Object.groupBy"]);
/** Methods of a function that call it, or give one that does. */
const CALLS = new Set(["apply", "bind", "call"]);
/** Methods every object has that tell whether it has a key. */
const OWN_KEY = new Set(["hasOwnProperty", "propertyIsEnumerable"]);

const NOTHING = new Set();

/** `(type, deep) => boolean` for the program in `sources`: whether a key
 * that `type`, or an object type in it (not when `deep` is false), does not
 * declare could be seen. */
export function shownShapes(ts, checker, sources, isProjectFile) {
  const { TypeFlags, ObjectFlags, SyntaxKind } = ts;
  const UNTYPED = TypeFlags.Any | TypeFlags.Unknown;
  const OPEN = TypeFlags.TypeParameter | TypeFlags.IndexedAccess | TypeFlags.Conditional | TypeFlags.Substitution;
  const OBJECT = UNTYPED | OPEN | TypeFlags.NonPrimitive | TypeFlags.Object;

  let everyType = false;
  let steps = 0;
  const shown = new Set();
  const shownDeep = new Set();
  const becomes = new Map(); // a type's key -> the keys of the types whose values become it
  const [flowed, paired] = [new Map(), new Map()];
  const firstTime = (seen, a, b) => {
    if (!seen.has(a)) seen.set(a, new Set());
    if (seen.get(a).has(b)) return false;
    seen.get(a).add(b);
    return true;
  };
  const step = (count = 1) => {
    steps += count;
    if (steps > MAX_STEPS) everyType = true;
    return !everyType;
  };

  // ---------------------------------------------------- what a type holds

  /** The object types a value of `type` can have: unions and intersections
   * taken apart, text and numbers left out. */
  function pieces(type) {
    if (type.isUnionOrIntersection()) return type.types.flatMap(pieces);
    if (type.flags & TypeFlags.TypeParameter && type.isThisType) {
      const own = checker.getBaseConstraintOfType(type);
      return own ? pieces(own) : [type];
    }
    return type.flags & OBJECT ? [type] : [];
  }
  const typeOf = (symbol) => checker.getTypeOfSymbol(symbol);
  const isHere = (symbol) => isProjectFile(symbol?.declarations?.[0]?.getSourceFile());
  const isMapped = (type) => (type.objectFlags & ObjectFlags.Mapped) !== 0;
  /** `Todo[]`, `Map<string, Todo>`, `Date`: a library type, which holds
   * what its type arguments say. One without a name (what
   * `Object.fromEntries` gives) holds what its properties say. */
  const isLibrary = (type) => (type.flags & TypeFlags.Object) !== 0 && !isMapped(type)
    && (checker.isTupleType(type) || (type.symbol?.declarations?.length > 0 && !isHere(type.symbol)
      && (type.symbol.flags & ts.SymbolFlags.TypeLiteral) === 0));
  /** The type arguments that values of `type` hold: of an iterable the
   * items, not the `any` that TReturn and TNext are when nobody says. */
  const argumentsOf = (type) => (type.objectFlags & ObjectFlags.Reference ? checker.getTypeArguments(type) : [])
    .filter((inner, i) => i === 0 || !isUntyped(inner) || !/Iterat|Iterable|Generator/.test(type.symbol?.name ?? ""));
  const isEmpty = (type) => checker.getPropertiesOfType(type).length === 0
    && checker.getIndexInfosOfType(type).length === 0
    && type.getCallSignatures().length === 0 && type.getConstructSignatures().length === 0;
  const isUntyped = (piece) => (piece.flags & UNTYPED) !== 0;
  const isOpen = (piece) => (piece.flags & OPEN) !== 0 || (isMapped(piece) && isEmpty(piece));
  /** `any`, `unknown`, `object`, `{}`, `Object`: takes a value of every
   * object type. */
  const isWide = (piece) => (piece.flags & (UNTYPED | TypeFlags.NonPrimitive)) !== 0
    || (piece.symbol?.name === "Object" && isLibrary(piece))
    || (!isOpen(piece) && !isLibrary(piece) && isEmpty(piece));
  // The instances of a generic type of the program are one type here.
  const keyOf = (piece) => (isHere(piece.symbol) ? piece.symbol : piece);

  /** The types right inside a value of `piece`: its fields, its elements. */
  function inside(piece) {
    if (!(piece.flags & TypeFlags.Object)) return [];
    if (isLibrary(piece)) return argumentsOf(piece);
    return [
      ...checker.getPropertiesOfType(piece).map(typeOf),
      ...checker.getIndexInfosOfType(piece).map((info) => info.type),
    ];
  }

  const held = new Map();
  /** Every object type in a value of `type`, at any depth. */
  function everything(type) {
    if (held.has(type)) return held.get(type);
    const found = new Set();
    const pending = pieces(type);
    while (pending.length > 0 && step()) {
      const piece = pending.pop();
      if (found.has(piece)) continue;
      found.add(piece);
      if (found.size > MAX_TYPES) everyType = true;
      for (const inner of inside(piece)) pending.push(...pieces(inner));
    }
    held.set(type, found);
    return found;
  }

  // ------------------------------------------------------------ the facts

  function markShown(key) {
    const pending = [key];
    while (pending.length > 0) {
      const next = pending.pop();
      if (shown.has(next)) continue;
      shown.add(next);
      if (next.flags !== undefined && next.isTypeParameter?.()) everyType = true;
      for (const key of becomes.get(next) ?? []) pending.push(key);
    }
  }

  /** The keys of a value of `type` itself are seen. */
  function list(type) {
    for (const piece of pieces(type)) {
      if (isUntyped(piece)) continue;
      if (isOpen(piece)) everyType = true;
      else if (!isLibrary(piece)) markShown(keyOf(piece));
    }
  }

  /** A value of `type` is seen whole, with all it holds. */
  function show(type) {
    let found = 0;
    const pending = pieces(type);
    while (pending.length > 0 && step()) {
      const piece = pending.pop();
      if (shownDeep.has(piece)) continue;
      shownDeep.add(piece);
      found += 1;
      if (found > MAX_TYPES) everyType = true;
      list(piece);
      for (const inner of inside(piece)) pending.push(...pieces(inner));
      // `JSON.stringify` shows what `toJSON()` gives.
      const own = isLibrary(piece) ? undefined : checker.getPropertyOfType(piece, "toJSON");
      for (const signature of own ? typeOf(own).getCallSignatures() : []) pending.push(...pieces(signature.getReturnType()));
    }
  }

  function link(from, to) {
    const [a, b] = [keyOf(from), keyOf(to)];
    if (a === b) return;
    if (!becomes.has(b)) becomes.set(b, new Set());
    becomes.get(b).add(a);
    if (shown.has(b)) markShown(a);
  }

  /** A value of type `from` is used as one of type `to`. `written`: the
   * fields that the place writes over after the value gave it its own
   * (`{ ...item, total: 1 }`), so what the value has there is not seen. */
  function flow(from, to, written = NOTHING) {
    if (from === to || (written === NOTHING && !firstTime(flowed, from, to))) return;
    const choices = new Set(members(to).filter((choice) => pieces(choice).length > 0));
    if (!step(choices.size)) return;
    // The choices that hold a type, by its key: two unions of many types
    // are not compared member by member.
    const holding = new Map();
    for (const choice of choices) {
      for (const b of pieces(choice)) {
        if (!holding.has(keyOf(b))) holding.set(keyOf(b), new Map());
        const same = holding.get(keyOf(b));
        if (!same.has(choice)) same.set(choice, []);
        same.get(choice).push(b);
      }
    }
    for (const value of members(from)) {
      if (choices.has(value)) continue;
      for (const a of pieces(value)) {
        if (!step()) return;
        if (isUntyped(a)) {
          // `rows.forEach(console.log)`: a callback of unknown type gets the
          // values.
          for (const given of [...choices].flatMap(pieces).flatMap((b) => b.getCallSignatures())) {
            given.parameters.forEach((symbol) => show(typeOf(symbol)));
          }
          continue;
        }
        const fitting = holding.get(keyOf(a));
        for (const choice of fitting?.keys() ?? choices) {
          if (!step()) return;
          for (const b of fitting?.get(choice) ?? pieces(choice)) pair(a, b, written);
          // A field only the new type declares shows what the value has
          // under that key.
          if (isRecord(a) && pieces(choice).some((b) => isRecord(b) && declaresMore(b, value, written))) list(a);
        }
      }
    }
  }
  const members = (type) => (type.isUnion() ? type.types : [type]);
  const isRecord = (piece) => (piece.flags & TypeFlags.Object) !== 0 && !isLibrary(piece) && !isOpen(piece);
  const declaresMore = (type, than, written) => checker.getIndexInfosOfType(than).length === 0
    && checker.getPropertiesOfType(type).some((p) => step() && !written.has(p.name) && !checker.getPropertyOfType(than, p.name));

  let depth = 0;
  function pair(a, b, written) {
    if (a === b || (written === NOTHING && !firstTime(paired, a, b)) || !step()) return;
    if (depth >= MAX_DEPTH) {
      everyType = true;
      return;
    }
    depth += 1;
    compare(a, b, written);
    depth -= 1;
  }

  function compare(a, b, written) {
    if (isWide(b) || isOpen(b) || isOpen(a)) {
      show(a);
      return;
    }
    // A function used as a callback: what the caller gives it becomes the
    // type of its parameter, whatever the expressions say.
    for (const given of b.getCallSignatures()) {
      for (const own of a.getCallSignatures()) {
        own.parameters.forEach((_, i) => {
          const [gets, wants] = [parameterAt(given, i), parameterAt(own, i)];
          if (gets && wants) flow(gets, wants);
        });
        flow(own.getReturnType(), given.getReturnType());
      }
    }
    if (isLibrary(a) || isLibrary(b)) {
      const [has, wants] = [argumentsOf(a), argumentsOf(b)];
      if (a.target !== undefined && a.target === b.target && has.length === wants.length) {
        has.forEach((type, i) => flow(type, wants[i]));
        return;
      }
      // `Todo[]` as `Iterable<Named>`: any type in one may become any in
      // the other.
      for (const y of everything(b)) {
        if (isWide(y) || isOpen(y)) show(a);
        else for (const x of everything(a)) if (step()) link(x, y);
      }
      return;
    }
    link(a, b);
    const indexes = checker.getIndexInfosOfType(b).map((info) => info.type);
    for (const property of checker.getPropertiesOfType(a)) {
      if (!step()) return;
      const other = checker.getPropertyOfType(b, property.name);
      if (other === property || written.has(property.name)) continue;
      for (const wanted of other ? [typeOf(other)] : indexes) flow(typeOf(property), wanted);
    }
    for (const info of checker.getIndexInfosOfType(a)) {
      const wanted = checker.getPropertiesOfType(b).map(typeOf);
      for (const type of [...wanted, ...indexes]) flow(info.type, type);
    }
  }

  function parameterAt(signature, i) {
    const last = signature.parameters.length - 1;
    const symbol = signature.parameters[Math.min(i, last)];
    if (symbol === undefined) return undefined;
    const type = typeOf(symbol);
    const rest = symbol.valueDeclaration?.dotDotDotToken !== undefined;
    if (!rest) return i <= last ? type : undefined;
    return checker.isArrayType(type) ? argumentsOf(type)[0] : type;
  }

  // ------------------------------------------------------- the expressions

  const at = (node) => checker.getTypeAtLocation(node);
  const isAny = (node) => (at(node).flags & TypeFlags.Any) !== 0;
  const givesUntyped = (type) => [...everything(type)].some(isUntyped);

  const libraryCall = libraryCalls(checker, isProjectFile);
  /** `Object.keys`, `String`: the library function a call calls. */
  function libraryName(call) {
    const { name: known } = libraryCall(call);
    if (known !== undefined) return known;
    const callee = call.expression;
    const [owner, name] = ts.isPropertyAccessExpression(callee)
      ? [callee.expression, `${callee.expression.getText()}.${callee.name.text}`]
      : [callee, callee.getText()];
    if (!ts.isIdentifier(owner)) return undefined;
    const symbol = checker.getSymbolAtLocation(owner);
    return symbol?.declarations?.length > 0 && !isHere(symbol) ? name : undefined;
  }

  /** What is in the array (or other iterable) that `...node` spreads. */
  function spreadInto(node, to) {
    for (const piece of pieces(at(node))) {
      if (isUntyped(piece)) continue;
      if (to === undefined || !isLibrary(piece)) show(piece);
      else for (const type of argumentsOf(piece)) flow(type, to);
    }
  }

  /** `Object.prototype.hasOwnProperty.call(config, key)` */
  const asksForKey = ({ expression: callee }) => ts.isPropertyAccessExpression(callee) && callee.name.text === "call"
    && ts.isPropertyAccessExpression(callee.expression) && OWN_KEY.has(callee.expression.name.text);

  /** The function that `f.call(..)`, `f.apply(..)` and `f.bind(..)` run. */
  function calledThrough({ expression: callee }) {
    if (!ts.isPropertyAccessExpression(callee) || !CALLS.has(callee.name.text)) return undefined;
    return at(callee.expression).getCallSignatures().length > 0 ? callee.expression : undefined;
  }

  /** `node`, given to `called` through its method `call`, `apply` or `bind`.
   * These take anything, so only `called` says what becomes of `node`: nothing
   * is known of a function of the library, nor of one that uses a `this` it
   * does not declare. */
  function handedOn(node, call, called) {
    const name = ts.isPropertyAccessExpression(called) ? called.name.text : undefined;
    if (name === "toString") return;
    const [own] = at(called).getCallSignatures().filter(({ declaration }) => isProjectFile(declaration?.getSourceFile()));
    const index = call.arguments.indexOf(node);
    if (own === undefined || ts.isSpreadElement(node)) {
      show(at(ts.isSpreadElement(node) ? node.expression : node));
    } else if (index === 0) {
      const [first] = own.declaration.parameters;
      const declared = first && ts.isIdentifier(first.name) && first.name.text === "this" ? at(first) : undefined;
      if (declared !== undefined) flow(at(node), declared);
      else if (ts.isFunctionDeclaration(own.declaration) || ts.isFunctionExpression(own.declaration)) show(at(node));
    } else if (call.expression.name.text === "apply") {
      const taken = own.parameters.map((_, i) => parameterAt(own, i)).filter((type) => type !== undefined);
      for (const type of pieces(at(node)).flatMap(argumentsOf)) for (const wants of taken) flow(type, wants);
    } else {
      const wants = parameterAt(own, index - 1);
      if (wants === undefined) show(at(node));
      else flow(at(node), wants);
    }
  }

  function argument(node, call) {
    const name = libraryName(call);
    const called = calledThrough(call);
    if (asksForKey(call)) {
      if (node === call.arguments[0]) list(at(node));
    } else if (called !== undefined) {
      handedOn(node, call, called);
    } else if (QUIET.has(name)) {
      flow(at(node), at(call));
    } else if (LISTS.has(name)) {
      if (node !== call.arguments[0]) return;
      const values = name === "Object.entries" || name === "Object.values";
      if (values && givesUntyped(at(call))) show(at(node));
      else list(at(node));
    } else if (name === "Object.assign") {
      // `Object.assign({}, a, b)` makes a value of the call's own type.
      if (!ts.isObjectLiteralExpression(call.arguments[0])) flow(at(node), at(call.arguments[0]));
      if (!ts.isExpressionStatement(call.parent)) flow(at(node), at(call));
    } else if (name === "Proxy" || (/^(Object|Reflect)\./.test(name) && !TYPED.has(name)) || isAny(call.expression)) {
      show(at(ts.isSpreadElement(node) ? node.expression : node));
    } else if (ts.isSpreadElement(node)) {
      spreadInto(node.expression, checker.getContextualType(node));
    } else {
      wanted(node);
    }
  }

  /** The type the place of an expression asks for. */
  function wanted(node) {
    // `{ ...config }` makes a value of the literal's type (`look`), and
    // `const { name, ...rest } = config` asks for no type: its names get
    // theirs from the value (`look` sees the rest).
    const { parent } = node;
    if (ts.isSpreadAssignment(parent)) return;
    const patterned = (ts.isVariableDeclaration(parent) || ts.isParameter(parent) || ts.isBindingElement(parent))
      && !parent.type && !ts.isIdentifier(parent.name);
    if (patterned) return;
    const type = checker.getContextualType(node);
    if (type !== undefined) flow(at(node), type);
  }

  function returned(expression, from) {
    const signature = checker.getSignatureFromDeclaration(from);
    if (signature === undefined) return;
    const type = signature.getReturnType();
    flow(at(expression), type);
    // The value of an async function, the items of a generator.
    for (const piece of pieces(type)) {
      if (isLibrary(piece)) for (const inner of argumentsOf(piece)) flow(at(expression), inner);
    }
  }

  const enclosingFunction = (node) => ts.findAncestor(node.parent, ts.isFunctionLike);

  /** Whether an object type in `type` does not declare `name`, which reading
   * it then shows (`r.extra` of a `Record<string, string>`). Of `A & B`,
   * the type of `Object.assign(a, b)`, one that does is enough. */
  const lacks = (type, name) => (type.isUnion() ? type.types.some((each) => lacks(each, name))
    : pieces(type).some(isRecord) && !checker.getPropertyOfType(type, name));

  /** What the name or pattern of `element` takes of the value around it, by
   * the type of that value. */
  function takenBy(element) {
    const whole = checker.getNonNullableType(at(element.parent));
    if (ts.isArrayBindingPattern(element.parent)) return pieces(whole).flatMap(argumentsOf);
    const name = element.propertyName ?? element.name;
    const property = ts.isComputedPropertyName(name) ? undefined : checker.getPropertyOfType(whole, name.text);
    return property ? [typeOf(property)] : checker.getIndexInfosOfType(whole).map((info) => info.type);
  }

  /** A function written for several signatures gets what each of them takes. */
  function overloaded(node) {
    const own = checker.getSignatureFromDeclaration(node);
    for (const other of node.symbol?.declarations ?? []) {
      if (other === node || other.kind !== node.kind || other.body !== undefined) continue;
      const signature = checker.getSignatureFromDeclaration(other);
      signature.parameters.forEach((_, i) => {
        const [gets, wants] = [parameterAt(signature, i), parameterAt(own, i)];
        if (gets && wants) flow(gets, wants);
      });
      if (!ts.isConstructorDeclaration(node)) flow(own.getReturnType(), signature.getReturnType());
    }
  }

  /** The members of a class may be used as those of the class or interface it
   * is one of, whose methods take less (`put(x: unknown)` as `put(x: Todo)`). */
  function overrides(node) {
    for (const base of (node.heritageClauses ?? []).flatMap((clause) => [...clause.types])) {
      const type = at(base);
      if (!isHere(type.symbol)) continue;
      for (const member of node.members) {
        const own = member.name && checker.getSymbolAtLocation(member.name);
        const other = own && checker.getPropertyOfType(type, own.name);
        if (other && other !== own) flow(typeOf(own), typeOf(other));
      }
    }
  }

  function look(node) {
    const { parent } = node;
    if (ts.isExpression(node) && !ts.isSpreadElement(node) && pieces(at(node)).length > 0) {
      if (!ts.isCallOrNewExpression(parent) || parent.expression === node) wanted(node);
    }
    if (ts.isFunctionLike(node) && node.body) overloaded(node);
    if (ts.isCallOrNewExpression(node)) {
      for (const arg of node.arguments ?? []) argument(arg, node);
    } else if (ts.isPropertyAccessExpression(node)) {
      const own = OWN_KEY.has(node.name.text);
      // A name the type does not have: the checker gives `any`. A method that
      // the library has and its types here do not may show what is in there.
      const unknown = isAny(node) && !checker.getSymbolAtLocation(node.name);
      if (own || unknown || lacks(at(node.expression), node.name.text)) list(at(node.expression));
      if (unknown) pieces(at(node.expression)).filter(isLibrary).forEach(show);
    } else if (ts.isElementAccessExpression(node)) {
      const key = node.argumentExpression;
      if (isAny(node)) show(at(node.expression));
      else if (!ts.isStringLiteralLike(key) || lacks(at(node.expression), key.text)) list(at(node.expression));
    } else if (ts.isIdentifier(node) && node.text === "arguments") {
      // Not a name of the program's. `arguments.length` shows nothing.
      if (checker.getSymbolAtLocation(node)?.declarations !== undefined || (parent.expression === node && parent.name?.text === "length")) return;
      const around = ts.findAncestor(parent, (n) => ts.isFunctionLike(n) && !ts.isArrowFunction(n));
      around?.parameters.forEach((parameter) => show(at(parameter)));
    } else if (ts.isClassLike(node)) {
      overrides(node);
    } else if (ts.isForInStatement(node)) {
      list(at(node.expression));
    } else if (ts.isThrowStatement(node)) {
      show(at(node.expression));
    } else if (ts.isSpreadAssignment(node)) {
      const later = parent.properties.slice(parent.properties.indexOf(node) + 1);
      const written = later.map((p) => p.name).filter((name) => name && !ts.isComputedPropertyName(name));
      flow(at(node.expression), at(parent), new Set(written.map((name) => name.text)));
    } else if (ts.isBindingElement(node)) {
      const name = node.propertyName ?? node.name;
      if (node.dotDotDotToken) {
        if (ts.isObjectBindingPattern(parent)) flow(at(parent), at(node.name));
      } else {
        // `const { server = {} } = config`: the name has the type `{}`.
        if (node.initializer) for (const type of takenBy(node)) flow(type, at(node.name));
        // `const { [key]: value } = config`, and a key the type does not declare.
        const isKnown = ts.isIdentifier(name) || ts.isStringLiteralLike(name) || ts.isNumericLiteral(name);
        if (ts.isObjectBindingPattern(parent) && (!isKnown || lacks(at(parent), name.text))) list(at(parent));
      }
    } else if ((ts.isVariableDeclaration(node) || ts.isParameter(node) || ts.isPropertyDeclaration(node))
      && node.initializer && !node.type && !ts.isObjectBindingPattern(node.name) && !ts.isArrayBindingPattern(node.name)) {
      // `const server = config.server ?? {}`: the name has a type `{}` of its own.
      flow(at(node.initializer), at(node.name));
    } else if (ts.isConditionalExpression(node)) {
      flow(at(node.whenTrue), at(node));
      flow(at(node.whenFalse), at(node));
    } else if (ts.isArrayLiteralExpression(node)) {
      for (const type of pieces(at(node)).flatMap(argumentsOf)) {
        for (const item of node.elements) {
          if (ts.isSpreadElement(item)) spreadInto(item.expression, type);
          else flow(at(item), type);
        }
      }
    } else if (ts.isBinaryExpression(node)) {
      const operator = node.operatorToken.kind;
      if (operator === SyntaxKind.InKeyword) {
        list(at(node.right));
      } else if (operator === SyntaxKind.EqualsToken) {
        // `({ name, ...rest } = config)`
        if (ts.isObjectLiteralExpression(node.left)) show(at(node.right));
      } else {
        flow(at(node.left), at(node));
        flow(at(node.right), at(node));
      }
    } else if (ts.isReturnStatement(node) || ts.isYieldExpression(node)) {
      const from = enclosingFunction(node);
      if (from && node.expression) returned(node.expression, from);
    } else if (ts.isArrowFunction(node)) {
      if (!ts.isBlock(node.body)) returned(node.body, node);
    } else if (ts.isTypePredicateNode(node)) {
      if (node.type && ts.isIdentifier(node.parameterName)) flow(at(node.parameterName), at(node.type));
    }
  }

  const visit = (node) => {
    if (everyType) return;
    look(node);
    ts.forEachChild(node, visit);
  };
  for (const source of sources) visit(source);

  const keepsEveryKey = (piece) => checker.getPropertiesOfType(piece).length === 0
    && checker.getIndexInfosOfType(piece).length > 0;
  return (type, deep = true) => {
    const all = deep ? [...everything(type)] : pieces(type);
    return everyType || all.some((piece) => isOpen(piece)
      || (!isUntyped(piece) && !isLibrary(piece) && !keepsEveryKey(piece) && shown.has(keyOf(piece))));
  };
}

/** `(e) => boolean`: whether an expression is the function `JSON.parse`, also
 * by another name (`const { parse } = JSON`, `const read = JSON.parse`) and
 * as `JSON["parse"]` or `globalThis.JSON.parse`. */
export function jsonParser(ts, checker, isProjectFile) {
  return (e) => {
    if (!ts.isIdentifier(e) && !ts.isPropertyAccessExpression(e) && !ts.isElementAccessExpression(e)) return false;
    // `declare global { interface JSON { parse(text: string): unknown } }`
    // gives it a second signature.
    return checker.getTypeAtLocation(e).getCallSignatures().some(({ declaration: method }) => method?.name?.text === "parse"
      && ts.isInterfaceDeclaration(method.parent) && method.parent.name.text === "JSON" && !isProjectFile(method.getSourceFile()));
  };
}

/** `isUntypedValue(node)`: whether the value of an expression may be one that
 * `JSON.parse` read, or a part of one, while its type says nothing of what
 * is in it (`isLoose`). An `any` or `unknown` value counts wherever it comes
 * from. A check leaves a type that says a little more (`any[]` after
 * `Array.isArray`, `object` after `typeof`); such a value is followed back
 * through variables, fields, parameters and results of the program. */
export function untypedValues(ts, checker, sources, isProjectFile) {
  const { TypeFlags, SyntaxKind } = ts;
  const UNTYPED = TypeFlags.Any | TypeFlags.Unknown;
  const at = (node) => checker.getTypeAtLocation(node);
  const isUntyped = (type) => (type.flags & UNTYPED) !== 0;

  const isParse = jsonParser(ts, checker, isProjectFile);
  const libraryCall = libraryCalls(checker, isProjectFile);

  /** Whether `type` is one for any JSON: text, numbers, and arrays and
   * dictionaries of the type itself (`type Json = string | Json[] | { [key:
   * string]: Json }`). It names no key. One of more types than the bound is
   * taken for such a type, which only makes the value a read. */
  function isAnyJson(type) {
    const seen = new Set();
    let again = false;
    const isJson = (t) => {
      if (seen.size > MAX_JSON_TYPES) return (again = true);
      if (t.isUnion()) {
        if (seen.has(t)) again = true;
        return seen.has(t) || (seen.add(t), t.types.every(isJson));
      }
      if (!(t.flags & TypeFlags.Object)) return (t.flags & (TypeFlags.TypeParameter | TypeFlags.Intersection)) === 0;
      if (seen.has(t)) return true;
      seen.add(t);
      if (checker.isArrayType(t)) return checker.getTypeArguments(t).every(isJson);
      const infos = checker.getIndexInfosOfType(t);
      return infos.length > 0 && t.getCallSignatures().length === 0 && infos.every((info) => isJson(info.type))
        && checker.getPropertiesOfType(t).every((p) => !isProjectFile(p.declarations?.[0]?.getSourceFile()));
    };
    return type.isUnion() && isJson(type) && again;
  }

  const loose = new Map();
  /** `any`, `any[]`, `[string, unknown][]`, `object`, `{}`, `{ rows: unknown }`. */
  function isLoose(type, depth = 0) {
    if (!loose.has(type)) {
      loose.set(type, false); // one that holds itself
      loose.set(type, depth <= MAX_LOOSE_DEPTH && saysNothing(type, (inner) => isLoose(inner, depth + 1)));
    }
    return loose.get(type);
  }
  function saysNothing(type, inner) {
    if (type.flags & (UNTYPED | TypeFlags.NonPrimitive)) return true;
    // `raw instanceof Object` leaves the type `Object`.
    if (type.symbol?.name === "Object" && !isProjectFile(type.symbol.declarations?.[0]?.getSourceFile())) return true;
    if (type.isUnion()) {
      if (isAnyJson(type)) return true;
      const objects = type.types.filter((t) => t.flags & (TypeFlags.Object | TypeFlags.NonPrimitive | TypeFlags.Intersection));
      return objects.length > 0 && objects.every(inner);
    }
    if (type.isIntersection()) return type.types.every(inner);
    if (!(type.flags & TypeFlags.Object)) return false;
    if (checker.isArrayType(type) || checker.isTupleType(type)) return checker.getTypeArguments(type).some(inner);
    if (type.getCallSignatures().length > 0 || type.getConstructSignatures().length > 0) return false;
    return checker.getPropertiesOfType(type).every((p) => inner(checker.getTypeOfSymbol(p)))
      && checker.getIndexInfosOfType(type).every((info) => inner(info.type));
  }

  // ------------------------------------------ what the program puts where

  const isAssignment = (kind) => kind >= SyntaxKind.FirstAssignment && kind <= SyntaxKind.LastAssignment;
  let given; // a variable, parameter or field -> the expressions put into it
  /** `part`: what is put in is this field of what `node` gives, `true` for
   * one that is not known. */
  const put = (symbol, node, part) => {
    if (symbol === undefined || node === undefined) return;
    if (!given.has(symbol)) given.set(symbol, []);
    given.get(symbol).push({ node, part });
  };
  const symbolOf = (node) => {
    // `{ rows }`: the variable, not the property.
    if (node.parent && ts.isShorthandPropertyAssignment(node.parent)) return checker.getShorthandAssignmentValueSymbol(node.parent);
    const symbol = checker.getSymbolAtLocation(ts.isElementAccessExpression(node) ? node.expression : node);
    return symbol && symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol;
  };
  /** The function of the program an expression is or names. */
  const functionOf = (node) => (ts.isArrowFunction(node) || ts.isFunctionExpression(node) ? node
    : at(node).getCallSignatures().map((s) => s.declaration).find((d) => d?.body && isProjectFile(d.getSourceFile())));

  function putInto(parameter, node) {
    if (parameter === undefined || !ts.isParameter(parameter)) return;
    if (!ts.isIdentifier(parameter.name)) {
      putApart(parameter.name, node);
      return;
    }
    // `constructor(private rows: unknown[])` is a field too.
    const symbols = ts.isParameterPropertyDeclaration(parameter, parameter.parent)
      ? checker.getSymbolsOfParameterPropertyDeclaration(parameter, parameter.name.text) : [symbolOf(parameter.name)];
    for (const symbol of symbols) put(symbol, node);
  }
  function putApart(pattern, node, inner) {
    for (const element of pattern.elements) {
      if (!ts.isBindingElement(element)) continue;
      const name = element.propertyName ?? element.name;
      // `{ id, ...rest }`: what is left has the keys that `node` gives.
      const isField = ts.isObjectBindingPattern(pattern) && element.dotDotDotToken === undefined;
      const part = !isField ? inner : inner === undefined && !ts.isComputedPropertyName(name) ? name.text : true;
      if (ts.isIdentifier(element.name)) put(symbolOf(element.name), node, part);
      else putApart(element.name, node, part);
    }
  }

  function gather(node) {
    // `(rows: unknown[] = JSON.parse(text))`, `const { rows = [] } = read()`
    if (ts.isParameter(node) && node.initializer) putInto(node, node.initializer);
    if (ts.isBindingElement(node) && node.initializer) {
      if (ts.isIdentifier(node.name)) put(symbolOf(node.name), node.initializer);
      else putApart(node.name, node.initializer);
    }
    if ((ts.isVariableDeclaration(node) || ts.isPropertyDeclaration(node)) && node.initializer) {
      if (ts.isIdentifier(node.name) || ts.isPropertyDeclaration(node)) put(symbolOf(node.name), node.initializer);
      else putApart(node.name, node.initializer);
    } else if (ts.isForOfStatement(node) && ts.isVariableDeclarationList(node.initializer)) {
      const { name } = node.initializer.declarations[0];
      if (ts.isIdentifier(name)) put(symbolOf(name), node.expression);
      else putApart(name, node.expression);
    } else if (ts.isBinaryExpression(node) && isAssignment(node.operatorToken.kind)) {
      put(symbolOf(node.left), node.right);
    } else if (ts.isPropertyAssignment(node) || ts.isShorthandPropertyAssignment(node)) {
      const wanted = checker.getContextualType(node.parent);
      const value = ts.isPropertyAssignment(node) ? node.initializer : node.name;
      if (wanted && !ts.isComputedPropertyName(node.name)) put(checker.getPropertyOfType(wanted, node.name.text), value);
    } else if (ts.isCallOrNewExpression(node)) {
      const args = node.arguments ?? [];
      // `Object.assign(config, JSON.parse(text))`
      const { name: called, args: [target, ...others] } = libraryCall(node);
      if (called === "Object.assign") others.forEach((arg) => put(symbolOf(target), arg));
      const parameters = checker.getResolvedSignature(node)?.declaration?.parameters ?? [];
      args.forEach((arg, i) => putInto(parameters[Math.min(i, parameters.length - 1)], arg));
      if (!ts.isPropertyAccessExpression(node.expression)) return;
      // `rows.push(row)` puts a value in, `rows.map(f)` hands one on.
      const owner = node.expression.expression;
      const method = node.expression.name.text;
      if (method === "set") put(symbolOf(owner), args[1]);
      else if (["push", "unshift", "splice", "fill", "add"].includes(method)) args.forEach((arg) => put(symbolOf(owner), arg));
      for (const arg of args) functionOf(arg)?.parameters.forEach((parameter) => putInto(parameter, owner));
    }
  }

  function returns(declaration) {
    if (!ts.isBlock(declaration.body)) return [declaration.body];
    const found = [];
    const visit = (node) => {
      if (ts.isReturnStatement(node) && node.expression) found.push(node.expression);
      if (!ts.isFunctionLike(node)) ts.forEachChild(node, visit);
    };
    ts.forEachChild(declaration.body, visit);
    return found;
  }

  /** Whether the value of `node` is one JSON.parse gave (true), else the
   * expressions it may come from, `{ node, part }` where that field of what
   * one gives may be it. `field`: this one of its fields is asked for, `true`
   * for any part of it. */
  function origins(node, field) {
    if (isParse(node)) return true;
    if (ts.isCallExpression(node)) {
      const declaration = checker.getResolvedSignature(node)?.declaration;
      if (declaration?.body && isProjectFile(declaration.getSourceFile())) return returns(declaration);
      if (isUntyped(at(node))) return true;
      // A library function gives what it got: `rows.filter(f)`,
      // `Object.values(raw)`, `lines.map((line) => JSON.parse(line))`.
      const callee = node.expression;
      const got = node.arguments.flatMap((arg) => {
        const own = functionOf(arg);
        return own ? returns(own) : [arg];
      });
      return ts.isPropertyAccessExpression(callee) ? [callee.expression, ...got] : got;
    }
    if (ts.isConditionalExpression(node)) return [node.whenTrue, node.whenFalse];
    if (ts.isBinaryExpression(node)) return [node.left, node.right];
    if (ts.isArrayLiteralExpression(node)) return [...node.elements];
    // The program writes the keys of an object literal, but not those of
    // what it spreads into it or puts in a field.
    if (ts.isObjectLiteralExpression(node)) {
      const isNamed = (p) => p.name !== undefined && !ts.isComputedPropertyName(p.name);
      const own = typeof field === "string" ? node.properties.filter((p) => isNamed(p) && p.name.text === field) : [];
      const from = own.length > 0 ? own : node.properties.filter((p) => ts.isSpreadAssignment(p) || field === true || (field !== undefined && !isNamed(p)));
      return from.flatMap((p) => (ts.isSpreadAssignment(p) ? [p] : ts.isPropertyAssignment(p) ? [{ node: p.initializer, isField: true }]
        : ts.isShorthandPropertyAssignment(p) ? [{ node: p.name, isField: true }] : []));
    }
    const isPart = ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node);
    if (!isPart && !ts.isIdentifier(node)) return [];
    const symbol = symbolOf(node);
    const from = given.get(symbol) ?? [];
    if (isPart) {
      const whole = at(node.expression);
      const isList = checker.isArrayType(whole) || checker.isTupleType(whole);
      return [...from, { node: node.expression, part: isList ? undefined : keyRead(node) ?? true }];
    }
    const own = symbol?.valueDeclaration;
    if (symbol === undefined || from.some((put) => put.node !== own?.initializer || !ts.isParameter(own))) return from;
    // A parameter nothing here gives a value but its default: the caller is
    // not known. `import * as all`: the declaration is a file, which has no
    // parent.
    const around = own?.parent;
    const caught = around !== undefined && ts.isCatchClause(around);
    return !caught && isUntyped(checker.getTypeOfSymbol(symbol)) ? true : from;
  }

  // What is asked of an expression: its value, any part of it, or one field.
  const [VALUE, PART] = [0, 1];
  const fields = [undefined, true]; // by the number of what is asked
  const numbers = new Map();
  const asked = (field) => {
    if (field === undefined) return VALUE;
    if (field === true || (!numbers.has(field) && numbers.size >= MAX_FIELDS)) return PART;
    if (!numbers.has(field)) numbers.set(field, fields.push(field) - 1);
    return numbers.get(field);
  };
  // The answers so far, by what was asked. One that comes from another name
  // is asked for once, however long the chain is.
  const read = [];
  const notRead = [];
  const has = (answers, what, node) => answers[what]?.has(node) ?? false;
  const add = (answers, what, node) => (answers[what] ??= new Set()).add(node);
  function isRead(start) {
    const seen = []; // by what is asked, an expression -> the step whose value it may be
    const pending = [{ node: start, what: VALUE }];
    while (pending.length > 0) {
      const step = pending.pop();
      const { what } = step;
      let { node } = step;
      while (ts.isParenthesizedExpression(node) || ts.isAsExpression(node) || ts.isSatisfiesExpression(node)
        || ts.isNonNullExpression(node) || ts.isTypeAssertionExpression(node) || ts.isAwaitExpression(node)
        || ts.isSpreadElement(node) || ts.isSpreadAssignment(node)) node = node.expression;
      if (has(seen, what, node) || has(notRead, what, node) || has(notRead, PART, node)) continue;
      (seen[what] ??= new Map()).set(node, step.to);
      const from = has(read, what, node) || origins(node, fields[what]);
      const here = { node, what };
      if (from === true) {
        for (let at = here; at !== undefined; at = seen[at.what].get(at.node)) add(read, at.what, at.node);
        return true;
      }
      // An array literal may hold more than a call takes.
      for (const next of from) {
        // The field asked for is that value; a field of a field is any part.
        const more = next.isField && what !== PART ? VALUE : next.part === undefined ? what : what === VALUE ? asked(next.part) : PART;
        pending.push({ node: next.node ?? next, what: more, to: here });
      }
    }
    seen.forEach((nodes, what) => { for (const node of nodes.keys()) add(notRead, what, node); });
    return false;
  }

  /** Whether the value may be one that `JSON.parse` gave, or a part of one. */
  function comesFromJson(node) {
    if (given === undefined) {
      given = new Map();
      const visit = (n) => {
        gather(n);
        ts.forEachChild(n, visit);
      };
      for (const source of sources) visit(source);
    }
    return isRead(node);
  }

  function isUntypedValue(node) {
    const type = at(node);
    return isUntyped(type) || (isLoose(type) && comesFromJson(node));
  }
  return { isLoose, isUntypedValue, comesFromJson };
}
