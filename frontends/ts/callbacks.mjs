// Function values of a TypeScript program (issue #158), for extract.mjs:
// what the functions a function type stands for do, which parameters a
// function keeps after it returns, and which kept functions Rust cannot
// hold.

/** A function kept past the call it is made in that Rust cannot hold:
 * `CALLBACK_OUTSIDE_V1 (<why>)`. */
export const CALLBACK_OUTSIDE_V1 = "stored callback outside the v1 range";

/** Library methods that call the function they are given and are done with
 * it when they return. */
const CALLS_ONLY = new Set([
  "map", "filter", "forEach", "some", "every", "find", "findIndex", "findLast", "findLastIndex", "sort", "toSorted",
  "reduce", "reduceRight", "flatMap", "replace", "replaceAll", "from",
]);

/** `units` is every function of the project by its declaration, `scan(body,
 * params)` gives a function's facts, and the rest are extract.mjs's own.
 *
 * A function type is kept as a unit: `fn.params[i].mutated` and `fn.throws`
 * say what some function of that type does, so a call through the type
 * (`entry.run(store)`) counts like a call of a function by name. */
export function functionValues({
  ts, checker, units, assignments, mutating, scan, bare, convertSignature, resolvedDeclaration, targetSymbol, unchangeable,
  isProjectFile, isLibFile, markUnsupported, note,
}) {
  const inProject = (node) => node !== undefined && isProjectFile(node.getSourceFile());

  // ------------------------------------------------------ function types

  /** The function types by what they take and give: units, with `sources`,
   * the units whose functions are values of the type (other types among
   * them), and `types`, every copy of the type in the IR. */
  const kinds = new Map();
  /** The first of them by where the signature is written: `(value: T) =>
   * void` in a generic class is one type, whatever `T` is at a use. */
  const written = new Map();

  /** Keeps `type`, the IR type extract.mjs made of `signature`. */
  function register(type, signature) {
    const key = JSON.stringify([type.params.map((p) => [p.ty, p.optional, p.rest]), type.returns]);
    let kind = kinds.get(key);
    if (kind === undefined) {
      kind = { fn: { params: type.params.map((p) => ({ ...p })), throws: false }, method: null, sources: new Set(), types: [] };
      kinds.set(key, kind);
    }
    kind.types.push(type);
    const first = written.get(signature.declaration) ?? kind;
    if (signature.declaration !== undefined) written.set(signature.declaration, first);
    if (first !== kind) {
      first.sources.add(kind);
      kind.sources.add(first);
    }
    return kind;
  }

  /** The type of a signature the project writes; undefined for a library's. */
  const known = new Map();
  function kindOf(signature) {
    if (!inProject(signature?.declaration)) return undefined;
    if (!known.has(signature)) known.set(signature, register(convertSignature(signature, 0), signature));
    return known.get(signature);
  }

  /** The signature of a function type, also of one that may be missing
   * (`handler?: ..`, `| null`). */
  function signatureOf(type) {
    const found = (type?.isUnion() ? type.types : [type])
      .flatMap((t) => (t ? checker.getSignaturesOfType(t, ts.SignatureKind.Call) : []));
    return found.length === 1 ? found[0] : undefined;
  }

  /** The type a function value is given to, else its own; undefined where a
   * library function calls it (`rows.map(..)`). */
  const kindAt = (e) => kindOf(signatureOf(checker.getContextualType(e)) ?? signatureOf(checker.getTypeAtLocation(e)));

  /** The type of the function value `call` calls (`entry.run(store)`,
   * `visit(row)`), undefined where a unit or a library function runs. */
  function called(call) {
    if (!ts.isCallExpression(call)) return undefined;
    const signature = checker.getResolvedSignature(call);
    return units.has(signature?.declaration) ? undefined : kindOf(signature);
  }

  /** The type of a function value passed by name (`rows.forEach(visit)`). */
  const named = (e) => (ts.isIdentifier(e) ? kindOf(signatureOf(checker.getTypeAtLocation(e))) : undefined);

  // --------------------------------------------- functions without a unit

  /** The functions that are no unit (an arrow in an argument, a function in
   * a function), as units, by their node. */
  const literals = new Map();
  const isLiteral = (node) => ts.isArrowFunction(node) || ts.isFunctionExpression(node)
    || (ts.isFunctionDeclaration(node) && node.body !== undefined && node.name !== undefined)
    || (ts.isMethodDeclaration(node) && ts.isObjectLiteralExpression(node.parent));

  function unitOf(node) {
    const known = units.get(node) ?? literals.get(node);
    if (known !== undefined) return known;
    const params = node.parameters.map((p, i) => ({
      name: ts.isIdentifier(p.name) ? p.name.text : `arg${i}`, rest: p.dotDotDotToken !== undefined, mutated: false,
    }));
    const unit = { fn: { params, throws: false }, method: null, facts: null };
    literals.set(node, unit);
    unit.facts = scan(node.body, node.parameters.filter((p) => ts.isIdentifier(p.name)));
    return unit;
  }

  /** The variable a name reads, also in `{ add }`. */
  const symbolOf = (name) => (ts.isShorthandPropertyAssignment(name.parent)
    ? checker.getShorthandAssignmentValueSymbol(name.parent) : checker.getSymbolAtLocation(name));

  /** The function a name stands for (`run: add`, `[add]`, `{ add }`,
   * `this.add`), undefined for any other value. */
  function functionNamed(name) {
    let decl = targetSymbol(symbolOf(name))?.valueDeclaration;
    if (decl !== undefined && ts.isVariableDeclaration(decl)) decl = decl.initializer && bare(decl.initializer);
    if (decl === undefined || ts.isClassDeclaration(decl) || !inProject(decl)) return undefined;
    return units.has(decl) || isLiteral(decl) ? decl : undefined;
  }

  // ------------------------------------------------- where a value goes

  /** The names of variables read in `body`, by the variable. */
  function namesIn(body) {
    const names = new Map();
    const visit = (node) => {
      if (ts.isIdentifier(node) && isRead(node)) {
        const symbol = symbolOf(node);
        if (!names.has(symbol)) names.set(symbol, []);
        names.get(symbol).push(node);
      }
      ts.forEachChild(node, visit);
    };
    body.forEach(visit);
    return names;
  }

  /** Whether the identifier `node` reads a value: no declaration, member
   * name, key or type. */
  function isRead(node) {
    const p = node.parent;
    return !ts.isPartOfTypeNode(node) && (p.name !== node || ts.isShorthandPropertyAssignment(p)) && p.propertyName !== node;
  }

  /** The places a variable's value is: where its name is read, and every
   * function between there and the variable, which holds it too. */
  function placesOf(symbol, names) {
    const homeOf = (node) => ts.findAncestor(node, ts.isFunctionLike);
    const home = symbol.valueDeclaration && homeOf(symbol.valueDeclaration.parent);
    const places = new Set();
    for (const name of names.get(symbol) ?? []) {
      places.add(name);
      for (let at = homeOf(name.parent); at !== undefined && at !== home; at = homeOf(at.parent)) places.add(at);
    }
    return places;
  }

  /** Whether the value at `places` (expressions, or functions declared by
   * name) may be there after the function it is in has returned: `kept`, or
   * `passed`, the parameters it is given to, one of which may keep it.
   * Calling it, asking whether it is there and giving it to a library method
   * that only calls it keep nothing; a local variable is followed. */
  function goes(places, names) {
    const passed = [];
    const seen = new Set(places);
    const follow = (name) => {
      const symbol = checker.getSymbolAtLocation(name);
      const decl = symbol?.valueDeclaration;
      if (decl === undefined || ts.findAncestor(decl.parent, ts.isFunctionLike) === undefined) return false;
      for (const place of placesOf(symbol, names)) seen.add(place);
      return true;
    };
    // A set gives what is added to it while it is walked, too.
    for (const place of seen) {
      if (ts.isFunctionDeclaration(place)) {
        if (!follow(place.name)) return { kept: true, passed };
        continue;
      }
      let at = place;
      let p = at.parent;
      const through = () => {
        if (ts.isParenthesizedExpression(p) || ts.isAsExpression(p) || ts.isNonNullExpression(p) || ts.isSatisfiesExpression(p)) return true;
        if (ts.isConditionalExpression(p)) return p.condition !== at;
        if (!ts.isBinaryExpression(p)) return false;
        const op = p.operatorToken.kind;
        if (op === ts.SyntaxKind.BarBarToken || op === ts.SyntaxKind.QuestionQuestionToken) return true;
        return (op === ts.SyntaxKind.AmpersandAmpersandToken || op === ts.SyntaxKind.CommaToken) && p.right === at;
      };
      while (through()) {
        at = p;
        p = p.parent;
      }
      if (onlyRead(at, p)) continue;
      if (ts.isVariableDeclaration(p) && ts.isIdentifier(p.name) && follow(p.name)) continue;
      if (ts.isBinaryExpression(p) && p.operatorToken.kind === ts.SyntaxKind.EqualsToken && ts.isIdentifier(p.left) && follow(p.left)) continue;
      const decl = ts.isCallExpression(p) || ts.isNewExpression(p) ? resolvedDeclaration(p) : undefined;
      const index = decl === undefined ? -1 : p.arguments.indexOf(at);
      if (index < 0) return { kept: true, passed };
      passed.push({ unit: units.get(decl), index });
    }
    return { kept: false, passed };
  }

  /** Whether `p` only calls the function `at` or asks whether it is there. */
  function onlyRead(at, p) {
    if (ts.isConditionalExpression(p) || ts.isPrefixUnaryExpression(p) || ts.isTypeOfExpression(p) || ts.isExpressionStatement(p)) return true;
    if (ts.isIfStatement(p) || ts.isWhileStatement(p) || ts.isDoStatement(p)) return true;
    if (ts.isBinaryExpression(p)) {
      if (assignments.has(p.operatorToken.kind)) return p.left === at;
      const other = bare(p.left === at ? p.right : p.left);
      return p.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken || p.operatorToken.kind === ts.SyntaxKind.CommaToken
        || other.kind === ts.SyntaxKind.NullKeyword || (ts.isIdentifier(other) && other.text === "undefined");
    }
    if (!ts.isCallExpression(p)) return false;
    if (p.expression === at) return true;
    return ts.isPropertyAccessExpression(p.expression) && CALLS_ONLY.has(p.expression.name.text)
      && isLibFile(checker.getResolvedSignature(p)?.declaration?.getSourceFile());
  }

  // ---------------------------------------------------- reading the code

  /** Whether a parameter's type is a function type, not a name of one or a
   * type with one in it: such a parameter is borrowed unless it is kept. */
  const isFunction = (ty) => ty.kind === "function"
    || (ty.kind === "union" && ty.types.every((t) => ["function", "undefined", "null"].includes(t.kind)));

  /** The function parameters of the units: `{ param, where }`. */
  const held = [];
  /** The functions written in the code: `{ node, owner, where }`, `owner`
   * the declaration of the unit they are in. */
  const made = [];
  /** All the code: `{ body, owner }`. */
  const code = [];

  /** Reads the function values in `body`, the code of the unit `owner`
   * declares (undefined: a module's top level). */
  function read(body, owner) {
    body = [].concat(body ?? []);
    code.push({ body, owner });
    const names = namesIn(body);
    const visit = (node) => {
      if (ts.isTypeNode(node)) return;
      if (isLiteral(node)) {
        const kind = ts.isFunctionDeclaration(node) ? undefined : kindAt(node);
        kind?.sources.add(unitOf(node));
        if (kind !== undefined || ts.isFunctionDeclaration(node)) made.push({ node, owner, where: goes([node], names) });
      } else if (ts.isIdentifier(node) && isValue(node)) {
        const fn = functionNamed(node);
        const e = node.parent.name === node && ts.isPropertyAccessExpression(node.parent) ? node.parent : node;
        if (fn !== undefined) kindAt(e)?.sources.add(unitOf(fn));
      }
      ts.forEachChild(node, visit);
    };
    body.forEach(visit);
    for (const [i, node] of (owner?.parameters ?? []).entries()) {
      const own = ts.isIdentifier(node.name) ? signatureOf(checker.getTypeAtLocation(node)) : undefined;
      if (own === undefined) continue;
      const param = units.get(owner).fn.params[i];
      const places = placesOf(checker.getSymbolAtLocation(node.name), names);
      if (isFunction(param.ty) && !param.rest) {
        const field = ts.isParameterPropertyDeclaration(node, owner);
        held.push({ param, where: field ? { kept: true, passed: [] } : goes(places, names) });
      }
      // Given to a type that asks for more (`(n) => void` where `(n, i) =>
      // void` is wanted), it is one of that type's functions.
      for (const place of places) {
        if (!ts.isIdentifier(place) || !isValue(place)) continue;
        const given = kindAt(place);
        const kind = kindOf(own);
        if (given !== undefined && kind !== undefined && given !== kind) given.sources.add(kind);
      }
    }
  }

  /** Whether an identifier is a value that is not called there: `add` in
   * `[add]`, `handle` in `use(this.handle)`. */
  function isValue(node) {
    let e = node;
    if (ts.isPropertyAccessExpression(node.parent) && node.parent.name === node) e = node.parent;
    else if (!isRead(node)) return false;
    return !(ts.isCallExpression(e.parent) && e.parent.expression === e);
  }

  // ------------------------------------------------------- the fixpoints

  /** What the functions of a type do, the type does; whether that is news. */
  function spread() {
    let changed = false;
    for (const { fn, sources } of kinds.values()) {
      for (const source of sources) {
        if (source.fn.throws && !fn.throws) changed = fn.throws = true;
        fn.params.forEach((p, i) => {
          const last = source.fn.params.at(-1);
          const from = source.fn.params[i] ?? (last?.rest ? last : undefined);
          if (from?.mutated && !p.mutated) changed = p.mutated = true;
        });
      }
    }
    return changed;
  }

  const keeps = ({ kept, passed }) => kept || passed.some(({ unit, index }) => {
    const param = unit.fn.params[index] ?? unit.fn.params.at(-1);
    return param !== undefined && (param.kept === true || param.rest || !isFunction(param.ty));
  });

  /** Writes what was found into the IR, once nothing changes any more. */
  function finish() {
    for (const { fn, types } of kinds.values()) {
      for (const type of types) {
        type.params.forEach((p, i) => { p.mutated = fn.params[i].mutated; });
        if (fn.throws) type.throws = true;
      }
    }
    for (let changed = true; changed;) {
      changed = false;
      for (const { param, where } of held) {
        if (param.kept !== true && keeps(where)) changed = param.kept = true;
      }
    }
    for (const { node, owner, where } of made) if (keeps(where)) checkKept(node, owner);
    checkGiven();
  }

  // ----------------------------------------- kept functions Rust cannot hold

  /** What the program changes after it is made, read once: `members`, the
   * members assigned outside the constructor of their class, by symbol,
   * `types`, the types of the objects, arrays and maps changed in place, and
   * `places`, where that is by the variable they start at. `calls` is every
   * call of a unit. */
  let changed;
  function changes() {
    if (changed !== undefined) return changed;
    changed = { members: new Set(), types: new Set(), places: new Map(), calls: [] };
    const changedAt = (e, node) => {
      const origin = originOf(e);
      if (!changed.places.has(origin)) changed.places.set(origin, []);
      changed.places.get(origin).push(node);
    };
    const inPlace = (e) => {
      changedAt(e, e);
      for (let at = bare(e); at.kind !== ts.SyntaxKind.ThisKeyword; at = bare(at.expression)) {
        changed.types.add(checker.typeToString(checker.getTypeAtLocation(at)));
        if (!ts.isPropertyAccessExpression(at) && !ts.isElementAccessExpression(at) && !ts.isCallExpression(at)) return;
      }
    };
    const visit = (node, making, owner) => {
      const constructing = making && !ts.isFunctionLike(node);
      const target = ts.isBinaryExpression(node) && assignments.has(node.operatorToken.kind) ? node.left
        : ts.isPrefixUnaryExpression(node) || ts.isPostfixUnaryExpression(node) ? node.operand
          : ts.isDeleteExpression(node) ? node.expression : undefined;
      const member = target && bare(target);
      if (member && (ts.isPropertyAccessExpression(member) || ts.isElementAccessExpression(member))) {
        inPlace(member.expression);
        const own = constructing && member.expression.kind === ts.SyntaxKind.ThisKeyword;
        if (!own && ts.isPropertyAccessExpression(member)) changed.members.add(checker.getSymbolAtLocation(member.name));
      }
      if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)
        && (mutating.has(node.expression.name.text) || units.get(resolvedDeclaration(node))?.method?.mutates_this)) {
        inPlace(node.expression.expression);
      }
      if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
        const decl = resolvedDeclaration(node);
        const unit = decl === undefined ? called(node) : units.get(decl);
        if (unit !== undefined) changed.calls.push({ node, owner, unit });
        node.arguments?.forEach((argument, i) => {
          if (unit?.fn.params[i]?.mutated) changedAt(argument, node);
        });
      }
      ts.forEachChild(node, (child) => visit(child, constructing, owner));
    };
    for (const { body, owner } of code) {
      const constructing = owner !== undefined && (ts.isConstructorDeclaration(owner) || ts.isClassDeclaration(owner));
      for (const node of body) visit(node, constructing, owner);
    }
    return changed;
  }

  /** Whether objects of a class change after they are made. */
  const objectsChange = (cls) => cls.members.some((m) => units.get(m)?.method?.mutates_this === true
    || (ts.isPropertyDeclaration(m) && changes().members.has(checker.getSymbolAtLocation(m.name))));

  /** What an expression is, or is a part of: a variable (`store` for
   * `store.items`, also through `const { items } = store`), by its symbol,
   * else the expression it starts with (`this`). */
  function originOf(e) {
    for (let i = 0; ; i++) {
      e = bare(e);
      while (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) e = bare(e.expression);
      if (!ts.isIdentifier(e)) return e;
      const symbol = targetSymbol(symbolOf(e));
      let decl = symbol?.valueDeclaration;
      while (decl !== undefined && ts.isBindingElement(decl)) decl = decl.parent.parent;
      const from = decl !== undefined && ts.isVariableDeclaration(decl) && decl.initializer && bare(decl.initializer);
      const part = from && (ts.isIdentifier(from) || ts.isPropertyAccessExpression(from) || ts.isElementAccessExpression(from)
        || from.kind === ts.SyntaxKind.ThisKeyword);
      if (!part || i === 16) return symbol;
      e = from;
    }
  }

  /** The place of the parameter of `owner` an expression is or is a part
   * of, else -1. */
  function parameterOf(e, owner) {
    const decl = originOf(e)?.valueDeclaration;
    return (owner?.parameters ?? []).findIndex((p) => ts.findAncestor(decl, (at) => at === p) !== undefined);
  }

  /** A function that stays after `owner` has returned holds what it uses. In
   * Rust that is a copy: of a parameter `owner` borrowed, of the object a
   * method runs on. Where `owner` changes the parameter, or the class changes
   * its objects, the copy would not show it, so the conversion stops. A copy
   * of a parameter whose type the program changes elsewhere is noted;
   * `checkGiven` looks at what calls give the parameter. */
  function checkKept(node, owner) {
    if (owner === undefined) return;
    const cls = ts.findAncestor(owner, ts.isClassDeclaration);
    const copies = new Set();
    let refused;
    const visit = (at, own) => {
      if (at.kind === ts.SyntaxKind.ThisKeyword && own) {
        const p = at.parent;
        const field = ts.isPropertyAccessExpression(p) ? checker.getSymbolAtLocation(p.name) : undefined;
        const type = field && checker.getTypeAtLocation(p);
        const value = type && (unchangeable(type) || (signatureOf(type) !== undefined && functionNamed(p.name) === undefined));
        if (!(value && !changes().members.has(field)) && objectsChange(cls)) refused ??= "it uses `this`, which changes";
      } else if (ts.isIdentifier(at) && isRead(at)) {
        const type = checker.getTypeAtLocation(at);
        const { fn } = units.get(owner);
        const index = parameterOf(at, owner);
        const param = fn.params[index];
        if (param !== undefined && !unchangeable(type) && signatureOf(type) === undefined) {
          if (param.mutated) refused ??= `it uses the parameter ${param.name}, which ${fn.name} changes`;
          else holding.push({ unit: units.get(owner), index });
          if (changes().types.has(checker.typeToString(type))) copies.add(param.pattern ?? param.name);
        }
      }
      const lexical = own && !(ts.isFunctionLike(at) && !ts.isArrowFunction(at) && at !== node);
      ts.forEachChild(at, (child) => visit(child, lexical));
    };
    visit(node, ts.isArrowFunction(node) && cls !== undefined);
    if (refused !== undefined) markUnsupported(node, `${CALLBACK_OUTSIDE_V1} (${refused})`);
    else for (const name of copies) note(node, name);
  }

  /** The parameters that kept functions hold a copy of. */
  const holding = [];

  /** Stops at a call that gives such a parameter an object that changes
   * afterwards. A parameter of the caller given on is one more of them. */
  function checkGiven() {
    const loop = (node) => ts.isIterationStatement(node, false);
    const within = (node, outer) => ts.findAncestor(node, (at) => at === outer) !== undefined;
    const after = (change, call, made) => {
      const home = ts.findAncestor(call, ts.isFunctionLike);
      if (ts.findAncestor(change, ts.isFunctionLike) !== home || change.pos > call.end) return true;
      for (let at = call.parent; at !== undefined && at !== home; at = at.parent) {
        if (loop(at) && within(change, at) && !within(made, at)) return true;
      }
      return false;
    };
    const seen = new Set();
    for (const { unit, index } of holding) {
      const key = unit.fn.params[index];
      if (seen.has(key)) continue;
      seen.add(key);
      for (const kind of kinds.values()) if (kind.sources.has(unit) && index < kind.fn.params.length) holding.push({ unit: kind, index });
      for (const { node, owner, unit: callee } of changes().calls) {
        const argument = callee === unit ? node.arguments?.[index] : undefined;
        if (argument === undefined) continue;
        const origin = originOf(argument);
        const place = parameterOf(argument, owner);
        const caller = units.get(owner);
        if (place >= 0 && !caller.fn.params[place].mutated) {
          holding.push({ unit: caller, index: place });
          continue;
        }
        const stale = place >= 0 || (origin?.kind === ts.SyntaxKind.ThisKeyword
          ? objectsChange(ts.findAncestor(node, ts.isClassLike))
          : (changes().places.get(origin) ?? []).some((change) => change !== node && after(change, node, origin.valueDeclaration)));
        if (stale) markUnsupported(node, `${CALLBACK_OUTSIDE_V1} (a function that stays uses ${argument.getText()}, which changes)`);
      }
    }
  }

  return { register, called, named, literals: () => literals.values(), read, spread, finish };
}
