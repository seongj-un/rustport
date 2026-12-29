// The order in which a program puts the keys of its object types in.
//
// JSON.stringify, Object.keys and console.log show an object's keys in the
// order they were put in, and a Rust struct shows its fields in the order
// they are declared. So an object type of the program has its fields in the
// order in which the program makes such objects, when object literals show
// the place of every key and agree (issue #224). Anything else leaves the
// order of the declaration.

import { libraryCalls } from "./library_calls.mjs";

/** How deep a value's type is compared with the type it is used as. */
const MAX_DEPTH = 6;
/** How many types are compared; past it no order is certain. */
const MAX_STEPS = 1_000_000;
/** How many instances of one generic type are compared with those of another;
 * past it no order is certain either. */
const MAX_INSTANCES = 5_000;
/** How many literals inside one another a spread is followed through. */
const MAX_SPREADS = 100;

/** `200`: JavaScript puts such keys first, the smallest before the others,
 * wherever a literal has them; so does the runtime when it writes JSON. */
const isArrayIndex = (name) => /^(0|[1-9]\d{0,9})$/.test(name) && Number(name) < 2 ** 32 - 1;

/** `(type, names) => { keys, places }`: the keys `names` of an interface or
 * object type of the program in the order its object literals put them in;
 * `names` itself, the order of the declaration, where that order is not
 * certain. With `places` a literal has another order than the declaration
 * all the same: it, and what does not agree or does not show its order.
 * With them `node`, the declaration, `made`, the first literal of the type,
 * and `tag`, the key that tells it from the other members of a union it is
 * used in. `isRead(node)`: whether the value of an `any` is JSON that the
 * runtime's `json_as` reads, which stops at an object in another order. */
export function createdOrder(ts, checker, sources, isProjectFile, isRead) {
  const { SymbolFlags, SyntaxKind, TypeFlags } = ts;
  const at = (node) => checker.getTypeAtLocation(node);
  const libraryCall = libraryCalls(checker, isProjectFile);
  const members = (type) => (type.isUnion() ? type.types.flatMap(members) : [type]);
  const isObject = (type) => (type.flags & (TypeFlags.Object | TypeFlags.Intersection)) !== 0;
  /** `any`, `unknown`, `object`, a type parameter: any object may be there. */
  const isOpen = (type) => (type.flags & (TypeFlags.Any | TypeFlags.Unknown | TypeFlags.NonPrimitive | TypeFlags.Instantiable)) !== 0;
  /** The part of a type that is an object literal's: `{ ...value, id }` with
   * a `value: T` is `T & { id }`. */
  const literalPart = (type) => (type.isIntersection() ? type.types : [type]).find(({ symbol }) =>
    symbol?.valueDeclaration && ts.isObjectLiteralExpression(symbol.valueDeclaration));
  /** The object literal that a type is the type of. */
  const literalOf = (type) => literalPart(type)?.symbol.valueDeclaration;
  const nodes = new Map();
  /** The interface or `{ .. }` of the program that a type is: a const may
   * have the same name, and is a declaration of the same symbol. */
  const typeNode = ({ symbol }) => {
    if (symbol && !nodes.has(symbol)) {
      nodes.set(symbol, symbol.declarations?.find((node) =>
        (ts.isInterfaceDeclaration(node) || ts.isTypeLiteralNode(node)) && isProjectFile(node.getSourceFile())));
    }
    return nodes.get(symbol);
  };
  /** Whether a type is a class of the program. */
  const isMade = ({ symbol }) => symbol?.valueDeclaration !== undefined && ts.isClassLike(symbol.valueDeclaration)
    && isProjectFile(symbol.valueDeclaration.getSourceFile());
  /** The instances of a generic type of the program are one type here. */
  const keyOf = (type) => literalPart(type)?.symbol ?? (typeNode(type) ? type.symbol : type);
  const note = (map, key, value) => {
    if (!map.has(key)) map.set(key, value);
  };

  // By `keyOf` of a type:
  const made = new Map(); // its literals
  const later = new Map(); // the keys assigned one by one, with a place
  const unknown = new Map(); // a place where a value gets in, or a key, that no literal shows
  const typed = new Map(); // the types of the program whose values get in, with a place
  const parsed = new Set(); // JSON gets in that `json_as` checks
  const unions = new Map(); // the unions its values are used as
  const compared = new Map(); // a type -> the types it was compared with -> how deep
  const instances = new Map(); // a type -> the types whose keys were gone through with its own -> how often
  let steps = 0;
  let tooMany = false;
  const step = () => !(tooMany ||= (steps += 1) > MAX_STEPS);
  let place; // the expression being looked at

  const entered = [new Map(), new Map()]; // a type -> how deep `unseen` met it, with and without `read`
  /** Values nobody knows the literals of get into all that `type` holds. */
  function unseen(type, read, depth = 0) {
    const met = entered[read ? 0 : 1];
    if (depth > MAX_DEPTH || met.get(type) <= depth) return;
    met.set(type, depth);
    for (const b of members(type).filter(isObject)) {
      if (!step()) return;
      if (read && typeNode(b)) parsed.add(keyOf(b));
      else note(unknown, keyOf(b), place);
      const held = typeNode(b) ? checker.getPropertiesOfType(b).map((p) => checker.getTypeOfSymbol(p)) : checker.getTypeArguments(b);
      // `Record<string, Todo>` holds its values under no key it names.
      const values = checker.getIndexInfosOfType(b).map(({ type }) => type);
      for (const inner of [...held, ...values]) unseen(inner, read, depth + 1);
    }
  }

  /** The type of the argument `i` of a call; `undefined` where it takes none. */
  function argument({ parameters }, i) {
    const last = parameters.at(-1);
    const rest = last?.valueDeclaration?.dotDotDotToken !== undefined && i >= parameters.length - 1;
    const parameter = rest ? last : parameters[i];
    const type = parameter && checker.getTypeOfSymbol(parameter);
    return rest ? checker.getTypeArguments(type)[Math.min(i - parameters.length + 1, checker.getTypeArguments(type).length - 1)] : type;
  }
  /** A function `a` is called as a `b`, or a class made as one: it gets what
   * a `b` gets, and gives what a `b` gives. */
  function called(a, b, kind, depth) {
    const own = checker.getSignaturesOfType(a, kind);
    if (own.length === 0) return;
    for (const as of checker.getSignaturesOfType(b, kind)) {
      for (const signature of own) {
        used(signature.getReturnType(), as.getReturnType(), depth);
        signature.parameters.forEach((_, i) => {
          const [given, taken] = [argument(as, i), argument(signature, i)];
          if (given && taken) used(given, taken, depth);
        });
      }
    }
  }
  /** The type that `for (const x of value)` goes through. */
  function iteratorOf(type) {
    const method = checker.getPropertiesOfType(type).find((p) => p.escapedName.startsWith("__@iterator"));
    return method && checker.getSignaturesOfType(checker.getTypeOfSymbol(method), ts.SignatureKind.Call)[0]?.getReturnType();
  }
  /** What a generic `a` holds is held by a generic `b` of another name: a
   * `Set<{ .. }>` as a `ReadonlySet<Todo>`. A `Map` as an `Iterable` gives
   * pairs, which it is not made with. */
  function held(a, b, depth) {
    const own = checker.getTypeArguments(a);
    for (const to of checker.getTypeArguments(b)) {
      if (!members(to).some(isObject)) continue;
      const fits = own.filter((from) => checker.isTypeAssignableTo(from, to));
      for (const from of fits) used(from, to, depth);
      if (fits.length > 0) continue;
      const [from, as] = [iteratorOf(a), iteratorOf(b)];
      if (from && as) used(from, as, depth);
      else unseen(to, false, depth);
    }
  }

  const isFunction = (type) => checker.getSignaturesOfType(type, ts.SignatureKind.Call).length > 0;
  /** What two instances of one generic type are made with: their methods are
   * not gone through, which may give ever new instances (`Box<Box<..>>`). */
  function madeWith(a, b, depth) {
    const [own, as] = [a, b].map((type) => (type.target ? checker.getTypeArguments(type) : type.aliasTypeArguments ?? []));
    if (own.length === as.length) own.forEach((type, i) => used(type, as[i], depth));
  }
  /** The values under the keys that a `Record<string, Todo>` leaves open. */
  function listed(a, b, depth) {
    for (const { keyType, type } of checker.getIndexInfosOfType(b)) {
      for (const own of checker.getIndexInfosOfType(a)) used(own.type, type, depth);
      if (!(keyType.flags & TypeFlags.String)) continue;
      for (const p of checker.getPropertiesOfType(a)) used(checker.getTypeOfSymbol(p), type, depth);
    }
  }

  /** `[Symbol.iterator]`: the checker does not find it by its name. */
  const isSymbolKey = ({ escapedName }) => escapedName.startsWith("__@");
  /** The property of `type` with the key of `p`. */
  const sameKey = (type, p) => (isSymbolKey(p)
    ? checker.getPropertiesOfType(type).find(({ escapedName }) => escapedName === p.escapedName)
    : checker.getPropertyOfType(type, p.name));
  /** What the index signatures of `type` say is under the key of `p`. */
  const underKey = (type, p) => checker.getIndexInfosOfType(type).filter(({ keyType }) => (keyType.flags & TypeFlags.Number
    ? String(Number(p.name)) === p.name : isSymbolKey(p) === ((keyType.flags & TypeFlags.ESSymbol) !== 0)));
  /** A value is used as a `b` that has more keys than all `types` it may
   * have: a `Base` as a `Derived`. Nobody knows what is under those. */
  function added(types, b, depth) {
    for (const p of checker.getPropertiesOfType(b)) {
      if (p.flags & SymbolFlags.Optional || types.some((type) => sameKey(type, p) || underKey(type, p).length > 0)) continue;
      unseen(typeNode(b) || isMade(b) ? checker.getTypeOfSymbol(p) : b, false, depth);
    }
  }

  /** A value of the type `from` is used as a `to`. */
  function used(from, to, depth = 0) {
    if (from === to || depth > MAX_DEPTH || compared.get(from)?.get(to) <= depth || !step()) return;
    note(compared, from, new Map());
    compared.get(from).set(to, depth);
    const all = members(to).filter(isObject);
    if (all.length > 1) {
      for (const b of all.filter(typeNode)) {
        note(unions, b.symbol, new Set());
        unions.get(b.symbol).add(to);
      }
    }
    const byKey = new Map();
    for (const b of all) {
      note(byKey, keyOf(b), []);
      byKey.get(keyOf(b)).push(b);
    }
    const larger = new Set(); // those of `all` with a key that a type of the value does not have
    for (const a of all.length > 0 ? members(from) : []) {
      if (isOpen(a)) unseen(to, isRead(place));
      if (!isObject(a)) continue;
      if (a.symbol?.name === "Promise") {
        used(checker.getAwaitedType(a) ?? a, checker.getAwaitedType(to) ?? to, depth + 1);
        continue;
      }
      const literal = literalOf(a);
      // A check leaves `Todo & { .. }`, which is a `Todo` still.
      const keys = a.isIntersection() ? a.types.map(keyOf) : [keyOf(a)];
      const same = keys.flatMap((key) => byKey.get(key) ?? []);
      const fits = same.length > 0 || all.length === 1 ? same : all.filter((b) => step() && checker.isTypeAssignableTo(a, b));
      for (const b of fits.length > 0 ? fits : all) {
        if (!step()) return;
        if (same.length > 0) {
          // `Box<{ .. }>` as a `Box<Todo>`: only what is in it is new.
        } else if (!literal) {
          note(typed, keyOf(b), new Map());
          note(typed.get(keyOf(b)), keyOf(a), place);
        } else if (all.length === 1 || fits.length > 0) {
          note(made, keyOf(b), new Set());
          made.get(keyOf(b)).add(literal);
        }
        called(a, b, ts.SignatureKind.Call, depth + 1);
        called(a, b, ts.SignatureKind.Construct, depth + 1);
        listed(a, b, depth + 1);
        const isInstance = a.target !== undefined && a.target === b.target;
        if (literal || typeNode(a) || (!isInstance && (typeNode(b) || isMade(a)))) {
          note(instances, keyOf(a), new Map());
          const times = (instances.get(keyOf(a)).get(keyOf(b)) ?? 0) + 1;
          instances.get(keyOf(a)).set(keyOf(b), times);
          tooMany ||= times > MAX_INSTANCES;
          for (const p of checker.getPropertiesOfType(b)) {
            const own = sameKey(a, p);
            const type = own && checker.getTypeOfSymbol(own);
            if (type && !(same.length > 0 && isFunction(type))) used(type, checker.getTypeOfSymbol(p), depth + 1);
            if (own) continue;
            const under = underKey(a, p);
            for (const info of under) used(info.type, checker.getTypeOfSymbol(p), depth + 1);
            if (under.length === 0 && !literal) larger.add(b);
          }
          if (same.length > 0) madeWith(a, b, depth + 1);
        } else if (isInstance || (checker.isArrayLikeType(a) && checker.isArrayLikeType(b))) {
          const inner = checker.getTypeArguments(b);
          checker.getTypeArguments(a).forEach((t, i) => used(t, inner[Math.min(i, inner.length - 1)] ?? t, depth + 1));
        } else {
          held(a, b, depth + 1);
        }
      }
    }
    for (const b of larger) added(members(from).filter(isObject), b, depth + 1);
  }

  /** The texts a key in brackets may have, if they are known. */
  const textsAt = (node) => {
    const types = members(at(node));
    return types.every((type) => type.isStringLiteral() || type.isNumberLiteral()) ? types.map((type) => String(type.value)) : undefined;
  };
  /** The one text a key in brackets has, if it has one. */
  const textOf = (node) => (textsAt(node)?.length === 1 ? textsAt(node)[0] : undefined);
  /** `todo.due = day`, `todo["due"] ??= day`, `({ day: todo.due } = plan)`. */
  function assigned(target, node) {
    if (ts.isObjectLiteralExpression(target)) {
      for (const p of target.properties) {
        const inner = ts.isPropertyAssignment(p) ? p.initializer : ts.isSpreadAssignment(p) ? p.expression : undefined;
        if (inner) assigned(inner, node);
      }
    } else if (ts.isArrayLiteralExpression(target)) {
      for (const inner of target.elements) assigned(ts.isSpreadElement(inner) ? inner.expression : inner, node);
    } else if (ts.isPropertyAccessExpression(target) || ts.isElementAccessExpression(target)) {
      const texts = ts.isPropertyAccessExpression(target) ? [target.name.text] : textsAt(target.argumentExpression);
      for (const type of members(checker.getNonNullableType(at(target.expression)))) {
        if (texts === undefined) note(unknown, keyOf(type), node);
        else note(later, keyOf(type), new Map());
        for (const name of texts ?? []) note(later.get(keyOf(type)), name, node);
      }
    }
  }

  /** `...input` and `...(due && { due })`: the checker names the type of
   * the literal around it for the value too, which is not one. */
  const isSpread = ({ parent }) => ts.isSpreadAssignment(parent)
    || ((ts.isParenthesizedExpression(parent) || ts.isConditionalExpression(parent) || ts.isBinaryExpression(parent)) && isSpread(parent));

  /** The type of a value, also of `{ .. } as any`. */
  function typeOf(node) {
    const inner = ts.isParenthesizedExpression(node) || ts.isAsExpression(node) || ts.isTypeAssertionExpression(node) ? node.expression : undefined;
    return inner && isOpen(at(node)) ? typeOf(inner) : at(node);
  }

  /** The values an expression or a function gives one of, with its type. */
  function oneOf(node) {
    if (ts.isConditionalExpression(node)) return [node.whenTrue, node.whenFalse].map((value) => [value, at(node)]);
    if (ts.isBinaryExpression(node) && [SyntaxKind.BarBarToken, SyntaxKind.QuestionQuestionToken].includes(node.operatorToken.kind)) {
      return [node.left, node.right].map((value) => [value, at(node)]);
    }
    if (ts.isArrayLiteralExpression(node)) {
      // Asked for once: the checker goes through all elements each time.
      const type = at(node);
      if (!checker.isArrayType(type)) return [];
      const [element] = checker.getTypeArguments(type);
      return node.elements.filter((value) => !ts.isSpreadElement(value)).map((value) => [value, element]);
    }
    const value = ts.isReturnStatement(node) ? node.expression : ts.isArrowFunction(node) && !ts.isBlock(node.body) ? node.body : undefined;
    const maker = value && ts.findAncestor(value, ts.isFunctionLike);
    const type = maker && checker.getSignatureFromDeclaration(maker)?.getReturnType();
    return type ? [[value, checker.getAwaitedType(type) ?? type]] : [];
  }

  /** `const rows = []`, `let last`: no type is written, and the checker makes
   * one of what is put in, which has only `any` as its context there. */
  const isUntyped = (variable) => {
    const node = variable?.valueDeclaration;
    if (!node || !(ts.isVariableDeclaration(node) || ts.isPropertyDeclaration(node)) || node.type) return false;
    const first = node.initializer;
    return !first || first.kind === SyntaxKind.NullKeyword || (ts.isIdentifier(first) && first.text === "undefined")
      || (ts.isArrayLiteralExpression(first) && first.elements.length === 0);
  };
  const unnamed = new Map(); // a key -> the literals with it that keep a type of their own
  function remember(literal) {
    for (const { name } of checker.getPropertiesOfType(at(literal))) {
      note(unnamed, name, []);
      unnamed.get(name).push(literal);
    }
  }
  const puts = new Map(); // such a variable -> the types put in, one for those that are the same to the checker
  function putIn(target, values) {
    const variable = checker.getSymbolAtLocation(target);
    if (!isUntyped(variable)) return;
    note(puts, variable, new Set());
    const types = puts.get(variable);
    for (const value of values) {
      place = value;
      if (ts.isObjectLiteralExpression(value)) remember(value);
      const type = at(value);
      let same = false;
      for (const other of types) {
        if (same || !step()) break;
        const [there, back] = [checker.isTypeAssignableTo(type, other), checker.isTypeAssignableTo(other, type)];
        if (there) used(type, other);
        if (back) used(other, type);
        same = there && back;
      }
      if (!same) types.add(type);
    }
  }

  /** The expression that a literal is written in as a part of its value. */
  function whole(node) {
    const { parent } = node;
    const part = ts.isParenthesizedExpression(parent) || ts.isArrayLiteralExpression(parent) || ts.isObjectLiteralExpression(parent)
      || ts.isPropertyAssignment(parent) || ts.isConditionalExpression(parent) || ts.isSpreadElement(parent) || ts.isSpreadAssignment(parent)
      || (ts.isBinaryExpression(parent) && parent.operatorToken.kind < SyntaxKind.FirstAssignment);
    return part ? whole(parent) : node;
  }
  /** Whether a literal keeps a type of its own: where such a value goes is
   * not always seen (a function or an object of a class used as an
   * interface, or `any` that a check or a `(t: Todo) => ..` gives a type
   * again). One that is written as a value of a named type gets into another
   * type as a value of that one; one that is only shown gets into none. */
  function isUnnamed(literal) {
    const type = checker.getContextualType(literal);
    const kinds = type ? members(type).filter(isObject) : [];
    // `T | PromiseLike<T>` of `Promise.resolve({ .. })` has the literal's too.
    if (kinds.length > 0 && !kinds.some(literalOf)) return false;
    const { parent } = whole(literal);
    return !(ts.isCallExpression(parent) && /^(JSON\.stringify|console\.\w+)$/.test(parent.expression.getText()));
  }

  /** One file for all those that imports join: a folder may hold more than
   * one program, and no value gets from one into another. A file that is no
   * module shares its names with all. */
  const joined = new Map(sources.map((source) => [source, source]));
  function programOf(source) {
    while (joined.get(source) !== source) {
      joined.set(source, joined.get(joined.get(source)));
      source = joined.get(source);
    }
    return source;
  }
  for (const source of sources) {
    const others = ts.isExternalModule(source) ? source.imports.map((name) => checker.getSymbolAtLocation(name)?.valueDeclaration) : sources;
    for (const other of others) if (joined.has(other)) joined.set(programOf(other), programOf(source));
  }

  const visit = (node) => {
    if (ts.isObjectLiteralExpression(node) && node.properties.length > 0 && isUnnamed(node)) remember(node);
    if (ts.isExpression(node) && !isSpread(node)) {
      const type = checker.getContextualType(node);
      place = node;
      if (type) used(typeOf(node), type);
    }
    // Of literals with the same keys the checker keeps the type of one.
    for (const [value, type] of oneOf(node)) {
      place = value;
      if (type) used(typeOf(value), type);
    }
    if (ts.isBinaryExpression(node) && node.operatorToken.kind >= SyntaxKind.FirstAssignment
      && node.operatorToken.kind <= SyntaxKind.LastAssignment) {
      assigned(node.left, node);
      putIn(ts.isElementAccessExpression(node.left) ? node.left.expression : node.left, [node.right]);
    }
    // `for (todo of rows)` with a `todo` that is there already.
    if ((ts.isForOfStatement(node) || ts.isForInStatement(node)) && !ts.isVariableDeclarationList(node.initializer)) {
      assigned(node.initializer, node);
      place = node.expression;
      const element = ts.isForOfStatement(node) && checker.getIndexTypeOfType(at(node.expression), ts.IndexKind.Number);
      if (element) used(element, at(node.initializer));
      else unseen(at(node.initializer), false);
    }
    if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)
      && ["push", "unshift"].includes(node.expression.name.text)) putIn(node.expression.expression, node.arguments);
    const { name: called, args: [first, from, ...more] } = ts.isCallExpression(node) ? libraryCall(node) : { args: [] };
    if (called === "Object.assign" && first !== undefined) {
      // `Object.assign({}, todo, { done })` has the keys as `todo` has them.
      const isAdded = (p) => (checker.getPropertyOfType(at(from), p.name)?.flags ?? SymbolFlags.Optional) & SymbolFlags.Optional;
      const isNew = ts.isObjectLiteralExpression(first) && first.properties.length === 0
        && more.every((value) => !isOpen(at(value)) && checker.getPropertiesOfType(at(value)).every((p) => !isAdded(p)));
      const types = members(at(first)).concat(isNew ? [] : members(at(node)).flatMap((type) => (type.isIntersection() ? type.types : [type])));
      for (const type of types) note(unknown, keyOf(type), node);
    }
    // Put in again, the key stands at the end.
    if (ts.isDeleteExpression(node) && (ts.isPropertyAccessExpression(node.expression) || ts.isElementAccessExpression(node.expression))) {
      for (const type of members(checker.getNonNullableType(at(node.expression.expression)))) note(unknown, keyOf(type), node);
    }
    ts.forEachChild(node, visit);
  };
  for (const source of sources) visit(source);

  /** The type whose order is asked for: its `symbol`, its `names` as they
   * are declared, the `index` of each, those that are always there
   * (`needed`), and what the types spread into it bring. */
  let top;
  const inside = new Set(); // the types being followed

  /** What a literal puts in. `order`: the keys, each after those before it;
   * `last`: the last of their declared places. `placed`: these keys, and
   * whether each is always there. `rest`: the type of a value spread in, the
   * one asked for or the `key` this is a literal of, which has the other keys
   * in the order of that type; `again`: the keys written after it.
   * `against`: the order is not the declared one. `cut`: where a key is whose
   * place the literal does not show; `clash`: two places of what is spread in
   * that do not agree. */
  function walk(literal, key) {
    const own = { order: [], last: -1, placed: new Map(), rest: undefined, again: new Map(), against: false };
    let open; // a spread value that may have any key

    /** Puts keys in at one place; how many of them are new. */
    const put = (names, node, sure) => {
      let [fresh, last] = [0, own.last];
      for (const name of names) {
        const i = top.index.get(name);
        if (i === undefined) continue;
        if (own.placed.has(name)) {
          // `{ ...(due && { due }), title, due }`: at one place or the other.
          if (!own.placed.get(name) && own.order.at(-1) !== name) own.cut ??= node;
          if (sure(name)) own.placed.set(name, true);
        } else if (own.rest) {
          note(own.again, name, node);
        } else {
          own.placed.set(name, sure(name));
          own.order.push(name);
          if (i < own.last) own.against = true;
          last = Math.max(last, i);
          fresh += 1;
        }
      }
      own.last = last;
      if (fresh > 0) own.cut ??= open;
      return fresh;
    };

    for (const p of literal.properties) {
      if (!ts.isSpreadAssignment(p)) {
        const name = ts.isComputedPropertyName(p.name) ? textOf(p.name.expression) : p.name.text;
        if (name === undefined) open ??= p;
        else put([name], p, () => true);
        continue;
      }
      const types = members(at(p.expression));
      // Its keys are being gone through: they are not known yet.
      if (types.some((type) => keyOf(type) !== key && inside.has(keyOf(type)))) own.cut ??= p;
      const brought = types.map((type) => brings(type, key)).filter((one) => one && (one.rest || one.open || one.names || one.order.length > 0));
      const sure = (name) => brought.length === types.length && brought.every((one) => one.sure.has(name));
      own.clash ??= brought.find((one) => one.clash)?.clash;
      if (brought.length > 0 && brought.every((one) => one.order && one.order.join("\n") === brought[0].order.join("\n"))) {
        for (const name of brought[0].order) put([name], p, sure);
      } else if (!own.rest) {
        // Any order: only the keys that are always there show anything.
        const keys = new Set(brought.flatMap((one) => [...(one.order ?? []), ...(one.names ?? [])]));
        let fresh = put([...keys].filter(sure), p, sure);
        for (const name of keys) {
          if (own.placed.has(name)) continue;
          own.placed.set(name, false);
          own.order.push(name);
          fresh += 1;
        }
        if (fresh > 1) own.cut ??= p;
      }
      if (brought.some((one) => one.open)) open ??= p;
      if (brought.some((one) => one.rest) && !own.rest) {
        own.rest = brought.find((one) => one.rest).rest;
        if (open || brought.length > 1) own.cut ??= open ?? p;
        if (top.names.some((name, i) => i < own.last && top.needed.has(name) && !own.placed.has(name))) own.against = true;
      }
    }
    return own;
  }

  /** The literals whose values get into the type `key`, and `open`, a place
   * where one gets in that no literal shows. Of literals with the same keys
   * the checker keeps the type of one: what gets into that type gets in. So
   * does what gets into another type whose values do. */
  function valuesOf(key, first = []) {
    const literals = new Set();
    const keys = new Set([key]);
    // Its type at once, and not those of all literals again for each key.
    const add = (literal) => {
      literals.add(literal);
      keys.add(literal.symbol);
    };
    [...first, ...(made.get(key) ?? [])].forEach(add);
    let open;
    for (const one of keys) {
      if (!step()) break;
      open ??= unknown.get(one);
      (made.get(one) ?? []).forEach(add);
      for (const [from, at] of typed.get(one) ?? []) {
        // Read from a file, given a key later, or made where nothing shows.
        if (from !== key && (parsed.has(from) || later.has(from) || !(made.has(from) || typed.has(from)))) open ??= at;
        keys.add(from);
      }
    }
    return { literals: [...literals], open };
  }

  /** The unnamed literals besides the `known` ones that could be a `type`,
   * and have two of its keys or more: nothing shows that none gets in. */
  function alike(type, known) {
    const names = checker.getPropertiesOfType(type).filter((p) => top.index.has(p.name));
    const needed = names.filter((p) => (p.flags & SymbolFlags.Optional) === 0).map((p) => unnamed.get(p.name) ?? []);
    const some = needed.length > 0 ? needed.reduce((a, b) => (b.length < a.length ? b : a)) : names.flatMap((p) => unnamed.get(p.name) ?? []);
    const seen = new Set(known);
    const program = programOf(typeNode(type).getSourceFile());
    const isGeneric = (type.typeParameters ?? type.aliasTypeArguments) !== undefined;
    return some.filter((literal) => {
      if (seen.has(literal) || programOf(literal.getSourceFile()) !== program || !step()) return false;
      seen.add(literal);
      const own = at(literal);
      const has = (p) => checker.getPropertyOfType(own, p.name) !== undefined;
      if (names.filter(has).length < 2) return false;
      return isGeneric ? names.every((p) => has(p) || p.flags & SymbolFlags.Optional) : checker.isTypeAssignableTo(own, type);
    });
  }

  /** What a spread value of `type` brings: its keys in `order`, or only
   * `names` when that is not certain; `sure`, those that are always there.
   * `rest`: it is of the type asked for, or of the one with the key `of`,
   * whose literal it is spread into. `open`: it may have any key. */
  function brings(type, of) {
    const key = keyOf(type);
    if (key === top.symbol || key === of) return { order: [], sure: key === of ? sureOf(type) : top.needed, rest: key };
    if (!top.brought.has(key)) {
      top.brought.set(key, undefined);
      top.brought.set(key, follow(type, key));
    }
    return top.brought.get(key);
  }

  /** The keys that are always there in a value of `type`. */
  const sureOf = (type) => new Set(checker.getPropertiesOfType(type)
    .filter((p) => top.index.has(p.name) && (p.flags & SymbolFlags.Optional) === 0).map((p) => p.name));

  function follow(type, key) {
    const names = checker.getPropertiesOfType(type).filter((p) => top.index.has(p.name)).map((p) => p.name);
    const sure = sureOf(type);
    const literal = literalOf(type);
    const any = isOpen(type) || checker.getIndexInfosOfType(type).length > 0
      || (isObject(type) && !literal && checker.getPropertiesOfType(type).length === 0);
    if (any) return { names, sure, open: true };
    const values = valuesOf(key, literal && [literal]);
    if (values.literals.length === 0 || values.open || parsed.has(key) || inside.size >= MAX_SPREADS) return names.length > 0 ? { names, sure } : undefined;
    inside.add(key);
    const { keys, places, seen, rest } = orderOfAll(type, key, values);
    inside.delete(key);
    return keys ? { order: keys.filter((name) => seen.has(name)), sure, rest } : { names, sure, clash: places };
  }

  /** `names` with each key after those in `before`, the first one that can
   * be next each time; undefined when there is none. */
  function sorted(names, before) {
    const after = new Map(names.map((name) => [name, []]));
    const waits = new Map(names.map((name) => [name, before.get(name).size]));
    for (const [name, all] of before) for (const other of all) after.get(other).push(name);
    const left = [...names];
    const out = [];
    while (left.length > 0) {
      const i = left.findIndex((name) => waits.get(name) === 0);
      if (i < 0) return undefined;
      const [name] = left.splice(i, 1);
      out.push(name);
      for (const next of after.get(name)) waits.set(next, waits.get(next) - 1);
    }
    return out;
  }

  /** The order in which `literals`, those of the type `key`, put its keys
   * in, when it is one: `{ keys, seen, rest }`, all keys, those that are in a
   * literal, and `rest` where the only literal has that of the type asked
   * for. Else `places`: two that do not agree, or a literal and what does not
   * show its order. `open`: a place where a value of the type gets in that is
   * none of them. `maybe`: nothing says that they all are of the type, so
   * there are `places` only where one has another order than declared. */
  function orderOf(key, literals, open, maybe = false) {
    const { names, index, needed, symbol } = top;
    const all = literals.map((literal) => [literal, walk(literal, key)]);
    const lacks = (own, name) => !own.rest && !own.placed.has(name);
    const seen = new Set(all.flatMap(([, own]) => own.order));

    /** Two places that show a key put in later out of its place in `keys`:
     * `todo.due = day` puts it at the end where the literal has none. One
     * key that is declared after those of the literal is in its place. */
    const addedLater = (keys) => {
      const place = new Map(keys.map((name, i) => [name, i]));
      const ends = all.map(([, own]) => own.order.reduce((end, name) => Math.max(end, place.get(name)), -1));
      for (const [name, node] of again) {
        const i = all.findIndex(([, own], i) => lacks(own, name) && ends[i] > place.get(name));
        if (i >= 0) return [all[i][0], node];
        seen.add(name);
      }
      let [added] = again.keys();
      for (const [name, node] of later.get(key) ?? []) {
        if (!index.has(name)) continue;
        for (const [i, [literal, own]] of all.entries()) {
          if (!lacks(own, name)) continue;
          added ??= name;
          if (keys !== names || added !== name || place.get(name) < ends[i]) return [literal, node];
        }
        seen.add(name);
      }
      return undefined;
    };

    /** The keys that are written after a value of the type itself and that it
     * may not have yet: they stand at the end. */
    const again = new Map(all.flatMap(([, own]) => [...own.again].filter(([name]) => all.some(([, other]) => lacks(other, name)))));
    /** Two of them that nothing puts in order: `{ ...todo, due }` here and
     * `{ ...todo, tags }` there. Each literal has to begin as the longest. */
    const unordered = () => {
      const written = all.map(([, own]) => [...own.again].filter(([name]) => again.has(name)));
      const longest = written.reduce((a, b) => (b.length > a.length ? b : a));
      for (const some of written) {
        const i = some.findIndex(([name], i) => name !== longest[i][0]);
        if (i >= 0) return [longest[i][1], some[i][1]];
      }
      return undefined;
    };

    // A place that is not shown leaves the declared order.
    let cut = all.find(([, own]) => own.cut)?.[1].cut;
    if (tooMany) cut ??= literals[0];
    if (key === symbol) {
      cut ??= all.find(([, own]) => [...needed].some((name) => lacks(own, name)))?.[0];
      cut ??= open;
    } else {
      const own = all.filter(([, { rest }]) => rest === key);
      if (all.length > 1) cut ??= all.find(([, { rest }]) => rest && rest !== key)?.[0];
      if (own.length === all.length) cut ??= own[0][0];
    }
    if (cut) {
      const against = all.find(([, own]) => own.against)?.[0];
      const places = all.find(([, own]) => own.clash)?.[1].clash ?? (against ? [against, cut] : addedLater(names));
      return { places: places ?? (maybe || !top.isShown ? undefined : [...new Set([literals[0], cut])]) };
    }
    const two = unordered();
    if (two) return { places: two };

    const before = new Map(names.map((name) => [name, new Set()])); // key -> the keys right before it
    let keys = names;
    const told = new Set();
    for (const [n, [literal, own]] of all.entries()) {
      const { order, rest } = own;
      const text = `${rest !== undefined} ${order.join("\n")} ${[...own.again.keys()].join("\n")}`;
      if (told.has(text)) continue;
      told.add(text);
      order.forEach((name, i) => i > 0 && before.get(name).add(order[i - 1]));
      if (rest && order.length > 0) {
        for (const name of names) if (!own.placed.has(name)) before.get(name).add(order.at(-1));
      }
      const added = [...own.again.keys()].filter((name) => again.has(name));
      added.forEach((name, i) => i > 0 && before.get(name).add(added[i - 1]));
      if (order.length > 0) for (const name of again.keys()) if (lacks(own, name)) before.get(name).add(order.at(-1));
      keys = sorted(names, before);
      if (keys) continue;
      const place = new Map(order.map((name, i) => [name, i]));
      const differs = all.slice(0, n).find(([, other]) => {
        const both = other.order.filter((name) => place.has(name) || rest).map((name) => place.get(name) ?? order.length);
        return both.some((at, i) => i > 0 && at < both[i - 1]);
      });
      return { places: [(differs ?? all[0])[0], literal] };
    }
    if (keys.every((name, i) => name === names[i])) keys = names;
    const places = addedLater(keys);
    return places ? { places } : { keys, seen, rest: all.length === 1 ? all[0][1].rest : undefined };
  }

  /** `orderOf` for the values of the `type` with the `key`, when it also
   * holds for the literals that could be one. */
  function orderOfAll(type, key, { literals, open }) {
    const found = orderOf(key, literals, open);
    const others = !found.places && typeNode(type) ? alike(type, literals) : [];
    if (others.length === 0 && !tooMany) return found;
    const { keys, places } = orderOf(key, [...literals, ...others], open, true);
    if (places) return { places };
    if (!keys || keys.every((name, i) => name === found.keys[i])) return found;
    const place = new Map(found.keys.map((name, i) => [name, i]));
    const other = others.find((literal) => walk(literal, key).order.some((name, i, all) => i > 0 && place.get(name) < place.get(all[i - 1])));
    return { places: [literals[0], other ?? others[0]] };
  }

  /** The text values a property of `type` has when it is always there and
   * nothing but text literals. */
  function textsOf(type, name) {
    const p = checker.getPropertyOfType(type, name);
    if (!p || p.flags & SymbolFlags.Optional) return undefined;
    const values = members(checker.getTypeOfSymbol(p));
    return values.every((v) => v.isStringLiteral()) ? values.map((v) => v.value) : undefined;
  }
  const tags = new Map();
  /** The key whose text tells the members of a union apart. */
  function tagOf(union) {
    if (tags.has(union)) return tags.get(union);
    const all = members(union).filter((type) => type.flags & TypeFlags.Object);
    const tag = checker.getPropertiesOfType(all[0]).map((p) => p.name).find((name) => {
      const texts = all.map((type) => textsOf(type, name));
      return texts.every(Boolean) && new Set(texts.flat()).size === texts.flat().length;
    });
    tags.set(union, tag);
    return tag;
  }

  return (type, names) => {
    const symbol = typeNode(type) && type.symbol;
    const values = valuesOf(symbol);
    if (values.literals.length === 0 && !values.open) return { keys: names };
    const words = names.filter((name) => !isArrayIndex(name));
    // Not looked up by name, which finds no `[Symbol.iterator]`.
    const texts = checker.getPropertiesOfType(type).filter((p) => !isArrayIndex(p.name) && !isFunction(checker.getTypeOfSymbol(p)));
    top = {
      // JSON shows no function.
      isShown: texts.length > 1,
      symbol, names: words, index: new Map(words.map((name, i) => [name, i])), brought: new Map(),
      needed: new Set(checker.getPropertiesOfType(type).filter((p) => (p.flags & SymbolFlags.Optional) === 0).map((p) => p.name)
        .filter((name) => !isArrayIndex(name))),
    };
    if (values.literals.length === 0) {
      // Values get in, and nothing shows of which literals.
      const others = alike(type, []);
      const places = others.length > 0 ? orderOf(symbol, others, values.open, true).places : undefined;
      return { keys: names, places: places ?? (top.isShown ? [values.open] : undefined), node: typeNode(type) };
    }
    const { keys = words, places } = orderOfAll(type, symbol, values);
    const tag = [...(unions.get(symbol) ?? [])].map(tagOf).find((name) => name !== undefined);
    return {
      keys: keys === words ? names : [...names.filter(isArrayIndex), ...keys],
      places, node: typeNode(type), made: values.literals[0], tag,
    };
  };
}
