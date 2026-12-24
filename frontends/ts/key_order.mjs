// The order in which a program puts the keys of its object types in.
//
// JSON.stringify, Object.keys and console.log show an object's keys in the
// order they were put in, and a Rust struct shows its fields in the order
// they are declared. So an object type of the program has its fields in the
// order in which the program makes such objects, when that is one order
// (issue #224).

/** How deep a value's type is compared with the type it is used as. */
const MAX_DEPTH = 6;

/** `(type, names) => { keys }`: the keys `names` of an interface or object
 * type of the program in the order its object literals put them in; `names`
 * itself, the order of the declaration, where they say nothing else. Where
 * the order is not one, `{ places }`: two literals that do not agree, or a
 * literal and an assignment that adds a key later. With them `node`, the
 * declaration, `made`, the first literal of the type, and `tag`, the key that tells it from the other
 * members of a union it is used in. */
export function createdOrder(ts, checker, sources, isProjectFile) {
  const { SymbolFlags, TypeFlags } = ts;
  const at = (node) => checker.getTypeAtLocation(node);
  /** The object literal that a type is the type of. */
  const literalOf = (type) => {
    const node = type.symbol?.valueDeclaration;
    return node && ts.isObjectLiteralExpression(node) ? node : undefined;
  };
  /** The interface or `{ .. }` of the program that a type is: a const may
   * have the same name, and is a declaration of the same symbol. */
  const typeNode = (type) => type.symbol?.declarations?.find((node) =>
    (ts.isInterfaceDeclaration(node) || ts.isTypeLiteralNode(node)) && isProjectFile(node.getSourceFile()));
  const declared = (type) => (typeNode(type) ? type.symbol : undefined);
  const members = (type) => (type.isUnion() ? type.types.flatMap(members) : [type]);

  const made = new Map(); // the symbol of a type -> its literals
  const later = new Map(); // the symbol of a type -> the keys assigned one by one, with a place
  const unions = new Map(); // the symbol of a type -> the unions its values are used as
  const compared = new Map();

  /** A value of the type `from` is used as a `to`. */
  function used(from, to, depth = 0) {
    if (from === to || depth > MAX_DEPTH || compared.get(from)?.has(to)) return;
    if (!compared.has(from)) compared.set(from, new Set());
    compared.get(from).add(to);
    for (const a of members(from)) {
      if (!(a.flags & TypeFlags.Object)) continue;
      if (a.symbol?.name === "Promise") {
        used(checker.getAwaitedType(a) ?? a, checker.getAwaitedType(to) ?? to, depth + 1);
        continue;
      }
      const targets = members(to).filter((b) => b.flags & TypeFlags.Object);
      for (const symbol of targets.length > 1 ? targets.map(declared) : []) {
        if (symbol) unions.set(symbol, (unions.get(symbol) ?? new Set()).add(to));
      }
      const literal = literalOf(a);
      for (const b of targets) {
        if (literal && declared(b) && (targets.length === 1 || checker.isTypeAssignableTo(a, b))) {
          if (!made.has(b.symbol)) made.set(b.symbol, new Set());
          made.get(b.symbol).add(literal);
        }
        if (literal || declared(a)) {
          for (const p of checker.getPropertiesOfType(b)) {
            const own = checker.getPropertyOfType(a, p.name);
            if (own) used(checker.getTypeOfSymbol(own), checker.getTypeOfSymbol(p), depth + 1);
          }
        } else if (a.target === b.target || (checker.isArrayLikeType(a) && checker.isArrayLikeType(b))) {
          const inner = checker.getTypeArguments(b);
          checker.getTypeArguments(a).forEach((t, i) => used(t, inner[Math.min(i, inner.length - 1)] ?? t, depth + 1));
        }
      }
    }
  }

  const visit = (node) => {
    if (ts.isExpression(node)) {
      const type = checker.getContextualType(node);
      if (type) used(at(node), type);
    }
    // `todo.due = day`
    if (ts.isBinaryExpression(node) && ts.isPropertyAccessExpression(node.left)
      && node.operatorToken.kind === ts.SyntaxKind.EqualsToken) {
      const symbol = declared(checker.getNonNullableType(at(node.left.expression)));
      if (symbol && !later.has(symbol)) later.set(symbol, new Map());
      if (symbol && !later.get(symbol).has(node.left.name.text)) later.get(symbol).set(node.left.name.text, node);
    }
    ts.forEachChild(node, visit);
  };
  for (const source of sources) visit(source);

  const walking = new Set(); // the literals and types whose order is being worked out
  /** The keys of a literal in order, as `[key, certain]`: not certain is
   * whether a key that something spread in may have stands before the keys
   * after it. */
  function keysOf(literal, symbol) {
    const keys = new Map();
    for (const p of literal.properties) {
      if (!ts.isSpreadAssignment(p)) {
        const name = p.name && !ts.isComputedPropertyName(p.name) ? p.name.text : undefined;
        if (name !== undefined && !keys.has(name)) keys.set(name, true);
        continue;
      }
      for (const type of members(at(p.expression))) {
        for (const [name, certain] of spreadIn(type, symbol)) if (!keys.has(name)) keys.set(name, certain);
      }
    }
    return [...keys];
  }

  /** The keys that a spread value of `type` puts into a value of `symbol`. */
  function spreadIn(type, symbol) {
    const props = checker.getPropertiesOfType(type);
    const own = literalOf(type) ?? declared(type);
    // The same type once more: its own order is what is looked for.
    if (own && (own === symbol || walking.has(own))) return props.map((p) => [p.name, false]);
    if (!own) return props.map((p) => [p.name, (p.flags & SymbolFlags.Optional) === 0]);
    walking.add(own);
    try {
      if (literalOf(type)) return keysOf(own, symbol);
      const names = props.map((p) => p.name);
      const { keys } = orderOf(own, names);
      const optional = new Set(props.filter((p) => p.flags & SymbolFlags.Optional).map((p) => p.name));
      return (keys ?? names).map((name) => [name, keys !== undefined && !optional.has(name)]);
    } finally {
      walking.delete(own);
    }
  }

  /** `names` with each key after those in `before`, the first one that can
   * be next each time; undefined when there is none. */
  function sorted(names, before) {
    const left = [...names];
    const out = [];
    while (left.length > 0) {
      const i = left.findIndex((name) => !left.some((other) => before.get(name).has(other)));
      if (i < 0) return undefined;
      out.push(...left.splice(i, 1));
    }
    return out;
  }

  function orderOf(symbol, names) {
    const literals = [...(made.get(symbol) ?? [])].map((literal) => [literal, keysOf(literal, symbol)]);
    // key -> the keys that come before it, and the literal that says so
    const before = new Map(names.map((name) => [name, new Map()]));
    let keys = names;
    for (const [literal, own] of literals) {
      const certain = [];
      let [differs, more] = [undefined, false];
      for (const [name, sure] of own) {
        if (!before.has(name)) continue;
        for (const other of certain) {
          differs ??= before.get(other).get(name);
          if (before.get(name).has(other)) continue;
          before.get(name).set(other, literal);
          more = true;
        }
        if (sure) certain.push(name);
      }
      if (more) keys = sorted(names, before);
      if (keys === undefined) return { places: [differs ?? literals[0][0], literal] };
    }
    if (keys.every((name, i) => name === names[i])) keys = names;
    // `todo.due = day` puts the key at the end where the literal has none:
    // one key that is declared after those of the literal is in its place.
    let added;
    for (const [name, node] of later.get(symbol) ?? []) {
      for (const [literal, own] of before.has(name) ? literals : []) {
        if (own.some(([key]) => key === name)) continue;
        added ??= name;
        const last = Math.max(...own.map(([key]) => names.indexOf(key)));
        if (keys !== names || added !== name || names.indexOf(name) < last) return { places: [literal, node] };
      }
    }
    return { keys };
  }

  /** The text values a property of `type` has when it is always there and
   * nothing but text literals. */
  function textsOf(type, name) {
    const p = checker.getPropertyOfType(type, name);
    if (!p || p.flags & SymbolFlags.Optional) return undefined;
    const values = members(checker.getTypeOfSymbol(p));
    return values.every((v) => v.isStringLiteral()) ? values.map((v) => v.value) : undefined;
  }
  function tagOf(symbol) {
    for (const union of unions.get(symbol) ?? []) {
      const all = members(union).filter((type) => type.flags & TypeFlags.Object);
      const tag = checker.getPropertiesOfType(all[0]).map((p) => p.name).find((name) => {
        const texts = all.map((type) => textsOf(type, name));
        return texts.every(Boolean) && new Set(texts.flat()).size === texts.flat().length;
      });
      if (tag !== undefined) return tag;
    }
    return undefined;
  }

  return (type, names) => {
    const symbol = declared(type);
    const [literal] = made.get(symbol) ?? [];
    return literal ? { ...orderOf(symbol, names), node: typeNode(type), made: literal, tag: tagOf(symbol) } : { keys: names };
  };
}
