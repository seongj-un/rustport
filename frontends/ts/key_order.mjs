// The order in which a program puts the keys of its object types in.
//
// JSON.stringify, Object.keys and console.log show an object's keys in the
// order they were put in, and a Rust struct shows its fields in the order
// they are declared. So an object type of the program has its fields in the
// order in which the program makes such objects, when object literals show
// the place of every key and agree (issue #224). Anything else leaves the
// order of the declaration.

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
      for (const inner of held) unseen(inner, read, depth + 1);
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
          if (typeNode(a)) {
            note(typed, keyOf(b), new Map());
            note(typed.get(keyOf(b)), keyOf(a), place);
          }
          if (!typeNode(a) || !literalOf(b)) note(unknown, keyOf(b), place);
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
            const own = checker.getPropertyOfType(a, p.name);
            const type = own && checker.getTypeOfSymbol(own);
            if (type && !(same.length > 0 && isFunction(type))) used(type, checker.getTypeOfSymbol(p), depth + 1);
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
  }

  /** The one text a key in brackets has, if it has one. */
  const textOf = (node) => {
    const type = at(node);
    return type.isStringLiteral() || type.isNumberLiteral() ? String(type.value) : undefined;
  };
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
      const name = ts.isPropertyAccessExpression(target) ? target.name.text : textOf(target.argumentExpression);
      for (const type of members(checker.getNonNullableType(at(target.expression)))) {
        if (name === undefined) note(unknown, keyOf(type), node);
        else {
          note(later, keyOf(type), new Map());
          note(later.get(keyOf(type)), name, node);
        }
      }
    }
  }

  /** `...input` and `...(due && { due })`: the checker names the type of
   * the literal around it for the value too, which is not one. */
  const isSpread = ({ parent }) => ts.isSpreadAssignment(parent)
    || ((ts.isParenthesizedExpression(parent) || ts.isConditionalExpression(parent) || ts.isBinaryExpression(parent)) && isSpread(parent));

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
   * interface). One that is written as a value of a named type, or as `any`,
   * gets into another type as a value of that one. */
  function isUnnamed(literal) {
    const type = checker.getContextualType(literal);
    const kinds = type ? members(type).filter(isObject) : [];
    // `T | PromiseLike<T>` of `Promise.resolve({ .. })` has the literal's too.
    if (kinds.length > 0 && !kinds.some(literalOf)) return false;
    const around = checker.getContextualType(whole(literal));
    return !(around && around.flags & (TypeFlags.Any | TypeFlags.Unknown | TypeFlags.NonPrimitive));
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
      if (type) used(at(node), type);
    }
    // Of literals with the same keys the checker keeps the type of one.
    place = node;
    for (const [value, type] of oneOf(node)) if (type) used(at(value), type);
    if (ts.isBinaryExpression(node) && node.operatorToken.kind >= SyntaxKind.FirstAssignment
      && node.operatorToken.kind <= SyntaxKind.LastAssignment) {
      assigned(node.left, node);
      putIn(ts.isElementAccessExpression(node.left) ? node.left.expression : node.left, [node.right]);
    }
    if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)
      && ["push", "unshift"].includes(node.expression.name.text)) putIn(node.expression.expression, node.arguments);
    if (ts.isCallExpression(node) && node.arguments.length > 0 && node.expression.getText() === "Object.assign") {
      for (const type of members(at(node.arguments[0]))) note(unknown, keyOf(type), node);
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
   * whether each is always there. `rest`: a value of the same type is spread
   * in, which has the other keys in the order of the type; `again`: the keys
   * written after it. `against`: the order is not the declared one. `cut`:
   * where a key is whose place the literal does not show; `clash`: two
   * places of what is spread in that do not agree. */
  function walk(literal) {
    const own = { order: [], last: -1, placed: new Map(), rest: false, again: new Map(), against: false };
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
      const brought = types.map(brings).filter((one) => one && (one.rest || one.open || one.names || one.order.length > 0));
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
        own.rest = true;
        if (open || brought.length > 1) own.cut ??= open ?? p;
        if (top.names.some((name, i) => i < own.last && top.needed.has(name) && !own.placed.has(name))) own.against = true;
      }
    }
    return own;
  }

  /** The literals whose values get into the type `key`, and `open`, a place
   * where one gets in that no literal shows. Of literals with the same keys
   * the checker keeps the type of one: what gets into that type gets in. */
  function valuesOf(key, first = []) {
    const literals = new Set([...first, ...(made.get(key) ?? [])]);
    let open = unknown.get(key);
    for (const { symbol } of literals) {
      if (!step()) break;
      for (const literal of made.get(symbol) ?? []) literals.add(literal);
      open ??= unknown.get(symbol) ?? [...(typed.get(symbol) ?? [])].find(([from]) => from !== key)?.[1];
    }
    return { literals: [...literals], open };
  }

  /** The literals of the other types whose values get into the type `key`. */
  function broughtBy(key) {
    const keys = new Set([key]);
    const literals = new Set();
    for (const one of keys) {
      if (!step()) break;
      for (const [from] of typed.get(one) ?? []) keys.add(from);
      for (const literal of made.get(one) ?? []) keys.add(literal.symbol) && literals.add(literal);
    }
    return literals;
  }
  /** The literals besides the `known` ones that could be a `type`: those of
   * types whose values get in, and the unnamed ones that have two of its keys
   * or more, as nothing shows that none gets in. */
  function alike(type, known) {
    const names = checker.getPropertiesOfType(type).filter((p) => top.index.has(p.name));
    const needed = names.filter((p) => (p.flags & SymbolFlags.Optional) === 0).map((p) => unnamed.get(p.name) ?? []);
    const some = needed.length > 0 ? needed.reduce((a, b) => (b.length < a.length ? b : a)) : names.flatMap((p) => unnamed.get(p.name) ?? []);
    const seen = new Set(known);
    const program = programOf(typeNode(type).getSourceFile());
    const isGeneric = (type.typeParameters ?? type.aliasTypeArguments) !== undefined;
    const brought = [...broughtBy(keyOf(type))].filter((literal) => !seen.has(literal));
    for (const literal of brought) seen.add(literal);
    return brought.concat(some.filter((literal) => {
      if (seen.has(literal) || programOf(literal.getSourceFile()) !== program || !step()) return false;
      seen.add(literal);
      const own = at(literal);
      const has = (p) => checker.getPropertyOfType(own, p.name) !== undefined;
      if (names.filter(has).length < 2) return false;
      return isGeneric ? names.every((p) => has(p) || p.flags & SymbolFlags.Optional) : checker.isTypeAssignableTo(own, type);
    }));
  }

  /** What a spread value of `type` brings: its keys in `order`, or only
   * `names` when that is not certain; `sure`, those that are always there.
   * `rest`: it is of the type itself. `open`: it may have any key. */
  function brings(type) {
    const key = keyOf(type);
    if (key === top.symbol) return { order: [], sure: top.needed, rest: true };
    if (!top.brought.has(key)) {
      top.brought.set(key, undefined);
      top.brought.set(key, follow(type, key));
    }
    return top.brought.get(key);
  }

  function follow(type, key) {
    const props = checker.getPropertiesOfType(type).filter((p) => top.index.has(p.name));
    const names = props.map((p) => p.name);
    const sure = new Set(props.filter((p) => (p.flags & SymbolFlags.Optional) === 0).map((p) => p.name));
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
   * literal, and whether the only literal has the `rest` of the type asked
   * for. Else `places`, if any of them has another order than declared.
   * `open`: a place where a value of the type gets in that is none of them. */
  function orderOf(key, literals, open) {
    const { names, index, needed, symbol } = top;
    const all = literals.map((literal) => [literal, walk(literal)]);
    const lacks = (own, name) => !own.rest && !own.placed.has(name);
    const seen = new Set(all.flatMap(([, own]) => own.order));

    /** Two places that show a key put in later out of its place in `keys`:
     * `todo.due = day` puts it at the end where the literal has none. One
     * key that is declared after those of the literal is in its place. */
    const addedLater = (keys) => {
      const place = new Map(keys.map((name, i) => [name, i]));
      const ends = all.map(([, own]) => own.order.reduce((end, name) => Math.max(end, place.get(name)), -1));
      const again = new Map(all.flatMap(([, own]) => [...own.again]));
      for (const [name, node] of again) {
        const i = all.findIndex(([, own], i) => lacks(own, name) && ends[i] > place.get(name));
        if (i >= 0) return [all[i][0], node];
      }
      let added;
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

    // A place that is not shown leaves the declared order.
    let cut = all.find(([, own]) => own.cut)?.[1].cut;
    if (tooMany) cut ??= literals[0];
    if (key === symbol) {
      cut ??= all.find(([, own]) => [...needed].some((name) => lacks(own, name)))?.[0];
      cut ??= open;
    } else if (all.length > 1) {
      cut ??= all.find(([, own]) => own.rest)?.[0];
    }
    if (cut) {
      const against = all.find(([, own]) => own.against)?.[0];
      return { places: all.find(([, own]) => own.clash)?.[1].clash ?? (against ? [against, cut] : addedLater(names)) };
    }

    const before = new Map(names.map((name) => [name, new Set()])); // key -> the keys right before it
    let keys = names;
    const told = new Set();
    for (const [n, [literal, own]] of all.entries()) {
      const { order, rest } = own;
      const text = `${rest} ${order.join("\n")}`;
      if (told.has(text)) continue;
      told.add(text);
      order.forEach((name, i) => i > 0 && before.get(name).add(order[i - 1]));
      if (rest && order.length > 0) {
        for (const name of names) if (!own.placed.has(name)) before.get(name).add(order.at(-1));
      }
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
    return places ? { places } : { keys, seen, rest: all[0][1].rest };
  }

  /** `orderOf` for the values of the `type` with the `key`, when it also
   * holds for the literals that could be one. */
  function orderOfAll(type, key, { literals, open }) {
    const found = orderOf(key, literals, open);
    const others = !found.places && typeNode(type) ? alike(type, literals) : [];
    if (others.length === 0 && !tooMany) return found;
    const { keys, places } = orderOf(key, [...literals, ...others], open);
    if (places) return { places };
    if (!keys || keys.every((name, i) => name === found.keys[i])) return found;
    const place = new Map(found.keys.map((name, i) => [name, i]));
    const other = others.find((literal) => walk(literal).order.some((name, i, all) => i > 0 && place.get(name) < place.get(all[i - 1])));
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
    top = {
      symbol, names: words, index: new Map(words.map((name, i) => [name, i])), brought: new Map(),
      needed: new Set(checker.getPropertiesOfType(type).filter((p) => (p.flags & SymbolFlags.Optional) === 0).map((p) => p.name)
        .filter((name) => !isArrayIndex(name))),
    };
    if (values.literals.length === 0) {
      // Values get in, and nothing shows of which literals.
      const others = alike(type, []);
      return { keys: names, places: others.length > 0 ? orderOf(symbol, others, values.open).places : undefined, node: typeNode(type) };
    }
    const { keys = words, places } = orderOfAll(type, symbol, values);
    const tag = [...(unions.get(symbol) ?? [])].map(tagOf).find((name) => name !== undefined);
    return {
      keys: keys === words ? names : [...names.filter(isArrayIndex), ...keys],
      places, node: typeNode(type), made: values.literals[0], tag,
    };
  };
}
