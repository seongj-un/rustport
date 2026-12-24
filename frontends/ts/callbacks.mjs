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

/** Library methods that give a part of their object. */
const GIVES = new Set(["get", "at", "find"]);

/** Library functions and classes that give a copy of what they are given. */
const COPIES = new Set(["keys", "values", "entries", "from", "fromEntries", "structuredClone", "Map", "Set"]);

/** `units` is every function of the project by its declaration, `scan(body,
 * params)` gives a function's facts, and the rest are extract.mjs's own.
 *
 * A function type is kept as a unit: `fn.params[i].mutated` and `fn.throws`
 * say what some function of that type does, so a call through the type
 * (`entry.run(store)`) counts like a call of a function by name. */
export function functionValues({
  ts, checker, units, assignments, mutating, scan, bare, convertSignature, resolvedDeclaration, targetSymbol, unchangeable,
  isProjectFile, isLibFile, markUnsupported, note, excerptOf,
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
    if (!ts.isPropertyAccessExpression(p.expression) || !CALLS_ONLY.has(p.expression.name.text)) return false;
    // By its name alone on an `any` (`JSON.parse(text).forEach(..)`).
    return (checker.getTypeAtLocation(p.expression.expression).flags & ts.TypeFlags.Any) !== 0
      || isLibFile(checker.getResolvedSignature(p)?.declaration?.getSourceFile());
  }

  // --------------------------------------------- functions seen to stay

  /** The names read in each unit's code, by its declaration. */
  const namesOf = new Map();
  const namesAt = (node) => namesOf.get(ts.findAncestor(node, (at) => namesOf.has(at)));

  /** Where the values of a function literal, a parameter or a variable (by
   * its symbol) go, as far as the code shows: `stays`, somewhere that is
   * there after the function they are in has returned (a field, a table of
   * the caller, the result), and `into`, the parameters, variables and
   * functions that take them. A call of a function the analysis does not
   * know shows nothing. */
  const flows = new Map();
  function flowOf(holder) {
    if (flows.has(holder)) return flows.get(holder);
    const flow = { stays: false, into: new Set() };
    flows.set(holder, flow);
    const decl = holder.valueDeclaration;
    const places = decl === undefined ? [holder] : placesOf(holder, namesAt(decl) ?? new Map());
    for (const place of places) {
      if (place === holder && ts.isFunctionDeclaration(place)) into(flow, checker.getSymbolAtLocation(place.name));
      else if (decl !== undefined && ts.isFunctionLike(place)) flow.into.add(place);
      else goesOn(flow, place);
    }
    return flow;
  }

  /** The variable or parameter `symbol` takes the value: one of a module
   * stays, like a field a constructor's parameter is. */
  function into(flow, symbol) {
    symbol = targetSymbol(symbol);
    const decl = symbol?.valueDeclaration;
    if (decl === undefined) return;
    if (ts.findAncestor(decl.parent, ts.isFunctionLike) === undefined) flow.stays = true;
    else if (ts.isParameter(decl) && ts.isParameterPropertyDeclaration(decl, decl.parent)) flow.stays = true;
    else flow.into.add(symbol);
  }
  const intoNames = (flow, name) => (ts.isIdentifier(name) ? into(flow, checker.getSymbolAtLocation(name))
    : name.elements.forEach((part) => { if (!ts.isOmittedExpression(part)) intoNames(flow, part.name); }));

  /** Library methods that put what they are given into their object, those
   * that give back something with it in it, and those that give a part of
   * their object, or something with its parts. */
  const PUTS = new Set(["push", "unshift", "splice", "fill", "set", "add"]);
  const WRAPS = new Set(["concat", "with", "of", "from", "assign", "freeze", "seal", "values", "entries", "fromEntries"]);
  const GIVES = new Set([
    "get", "at", "pop", "shift", "find", "findLast", "values", "entries", "slice", "concat", "with", "filter", "sort",
    "toSorted", "reverse", "toReversed", "bind",
  ]);
  const TABLES = new Set(["Map", "Set", "Array", "WeakMap", "WeakSet"]);
  const inLibrary = (call) => isLibFile(checker.getResolvedSignature(call)?.declaration?.getSourceFile());

  /** Follows the value of the expression `e` to what takes it. */
  function goesOn(flow, e) {
    const p = e.parent;
    if (ts.isParenthesizedExpression(p) || ts.isAsExpression(p) || ts.isNonNullExpression(p) || ts.isSatisfiesExpression(p)
      || ts.isSpreadElement(p) || ts.isArrayLiteralExpression(p) || (ts.isConditionalExpression(p) && p.condition !== e)) {
      goesOn(flow, p);
    } else if (ts.isPropertyAssignment(p) || ts.isShorthandPropertyAssignment(p) || ts.isSpreadAssignment(p)) {
      goesOn(flow, p.parent);
    } else if (ts.isObjectLiteralExpression(p)) {
      goesOn(flow, p); // a method of it
    } else if (ts.isPropertyDeclaration(p)) {
      flow.stays = true;
    } else if (ts.isVariableDeclaration(p)) {
      intoNames(flow, p.name);
    } else if (ts.isForOfStatement(p)) {
      if (p.expression === e && ts.isVariableDeclarationList(p.initializer)) intoNames(flow, p.initializer.declarations[0].name);
    } else if (ts.isBinaryExpression(p)) {
      const op = p.operatorToken.kind;
      if (assignments.has(op)) {
        if (p.right === e) putInto(flow, p.left, true);
      } else if (op === ts.SyntaxKind.BarBarToken || op === ts.SyntaxKind.QuestionQuestionToken
        || ((op === ts.SyntaxKind.AmpersandAmpersandToken || op === ts.SyntaxKind.CommaToken) && p.right === e)) goesOn(flow, p);
    } else if (ts.isReturnStatement(p) || (ts.isArrowFunction(p) && p.body === e)) {
      const home = ts.findAncestor(p, ts.isFunctionLike);
      const given = home.parent;
      if (units.has(home)) flow.stays = true;
      else if (ts.isCallExpression(given) && ts.isPropertyAccessExpression(given.expression)
        && ["map", "flatMap", "from"].includes(given.expression.name.text)) goesOn(flow, given); // `names.map((n) => () => ..)`
    } else if (ts.isElementAccessExpression(p)) {
      if (p.expression === e) goesOn(flow, p);
    } else if (ts.isPropertyAccessExpression(p)) {
      if (!ts.isCallExpression(p.parent) || p.parent.expression !== p) goesOn(flow, p);
      else if (GIVES.has(p.name.text)) goesOn(flow, p.parent);
    } else if (ts.isCallExpression(p) || ts.isNewExpression(p)) {
      const index = p.arguments?.indexOf(e) ?? -1;
      if (index >= 0) givenTo(flow, p, index);
    }
  }

  /** The value is an argument of `call`. */
  function givenTo(flow, call, index) {
    const decl = resolvedDeclaration(call) ?? literalCalled(call);
    if (decl !== undefined) {
      const params = decl.parameters ?? [];
      const param = params[index] ?? (params.at(-1)?.dotDotDotToken ? params.at(-1) : undefined);
      if (param === undefined) return;
      if (ts.isIdentifier(param.name) && !ts.isParameterPropertyDeclaration(param, decl)) into(flow, checker.getSymbolAtLocation(param.name));
      else if (ts.isIdentifier(param.name)) flow.stays = true;
      else intoNames(flow, param.name);
      return;
    }
    if (!inLibrary(call)) return;
    if (ts.isNewExpression(call)) {
      if (ts.isIdentifier(call.expression) && TABLES.has(call.expression.text)) goesOn(flow, call); // `new Map([..])`
    } else if (ts.isPropertyAccessExpression(call.expression)) {
      if (PUTS.has(call.expression.name.text)) putInto(flow, call.expression.expression, false);
      else if (WRAPS.has(call.expression.name.text) && !ts.isFunctionLike(call.arguments[index])) goesOn(flow, call);
    }
  }

  /** The function in a function a call calls by its name. */
  function literalCalled(call) {
    const decl = checker.getResolvedSignature(call)?.declaration;
    return decl !== undefined && isLiteral(decl) && namesAt(decl) !== undefined ? decl : undefined;
  }

  /** The value is put into the object `e`, or `whole`, takes its place: it
   * stays unless a variable made in the same function holds that. */
  function putInto(flow, e, whole) {
    for (let i = 0; i < 64; i++) {
      e = bare(e);
      if (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) e = e.expression;
      else if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) e = e.expression.expression;
      else if (ts.isBinaryExpression(e) && [ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken].includes(e.operatorToken.kind)) e = e.left;
      else if (ts.isIdentifier(e)) {
        const symbol = targetSymbol(checker.getSymbolAtLocation(e));
        let decl = symbol?.valueDeclaration;
        if (decl === undefined) return;
        if (ts.isParameter(decl) && !(whole && i === 0)) {
          flow.stays = true;
          return;
        }
        into(flow, symbol);
        while (ts.isBindingElement(decl)) decl = decl.parent.parent;
        const from = !ts.isVariableDeclaration(decl) || (whole && i === 0) ? undefined
          : ts.isForOfStatement(decl.parent.parent) ? decl.parent.parent.expression : decl.initializer;
        // `const list = this.lists.get(name) ?? []`: a part of that object.
        if (from === undefined || !isPart(from)) return;
        e = from;
      } else {
        flow.stays = true; // `this`, or an object the code does not name
        return;
      }
    }
  }
  const isPart = (e) => {
    e = bare(e);
    return ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e) || ts.isIdentifier(e)
      || e.kind === ts.SyntaxKind.ThisKeyword || ts.isBinaryExpression(e)
      || (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression) && GIVES.has(e.expression.name.text));
  };

  /** Those of `holders` whose values stay, over every step. */
  function staying(holders) {
    const from = new Map();
    const all = new Set(holders);
    for (const holder of all) {
      for (const next of flowOf(holder).into) {
        all.add(next);
        if (!from.has(next)) from.set(next, []);
        from.get(next).push(holder);
      }
    }
    const stay = new Set([...all].filter((holder) => flowOf(holder).stays));
    for (const holder of stay) for (const giver of from.get(holder) ?? []) stay.add(giver);
    return stay;
  }

  // ---------------------------------------------------- reading the code

  /** Whether a parameter's type is a function type, not a name of one or a
   * type with one in it: such a parameter is borrowed unless it is kept. */
  const isFunction = (ty) => ty.kind === "function"
    || (ty.kind === "union" && ty.types.every((t) => ["function", "undefined", "null"].includes(t.kind)));

  /** The function parameters of the units: `{ param, where }`. */
  const held = [];
  /** The functions written in the units: `{ node, owner }`, `owner` the
   * declaration of the unit they are in. */
  const made = [];
  /** All the code: `{ body, owner }`. */
  const code = [];

  /** Reads the function values in `body`, the code of the unit `owner`
   * declares (undefined: a module's top level). */
  function read(body, owner) {
    body = [].concat(body ?? []);
    code.push({ body, owner });
    const names = namesIn(body);
    if (owner !== undefined) namesOf.set(owner, names);
    const visit = (node) => {
      if (ts.isTypeNode(node)) return;
      if (isLiteral(node)) {
        const kind = ts.isFunctionDeclaration(node) ? undefined : kindAt(node);
        kind?.sources.add(unitOf(node));
        if (owner !== undefined) made.push({ node, owner });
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
    const stay = staying(made.map(({ node }) => node));
    for (const { node, owner } of made) if (stay.has(node)) checkKept(node, owner);
    checkGiven();
  }

  // ----------------------------------------- kept functions Rust cannot hold

  /** What the program changes after it is made, read once: `members`, the
   * members assigned outside the constructor of their class and those with
   * an object that is changed in place, by symbol, `whole`, the classes with
   * a method that changes its object where no member is seen, `types`, the
   * types of the objects, arrays and maps changed in place, and `places`,
   * where that is by the variable they start at. `calls` is every call of a
   * unit. */
  let changed;
  function changes() {
    if (changed !== undefined) return changed;
    changed = { members: new Set(), whole: new Set(), types: new Set(), places: new Map(), calls: [] };
    let seen = false;
    const changedAt = (e, node, making) => {
      const origin = originOf(e);
      for (const member of membersOf(e)) {
        if (!(making && origin?.kind === ts.SyntaxKind.ThisKeyword)) changed.members.add(member);
        seen = true;
      }
      if (!changed.places.has(origin)) changed.places.set(origin, []);
      changed.places.get(origin).push(node);
    };
    const typeOf = (e) => checker.typeToString(checker.getTypeAtLocation(e));
    const inPlace = (e, making) => {
      changedAt(e, e, making);
      for (let at = bare(e); at.kind !== ts.SyntaxKind.ThisKeyword || classOf(at) === undefined; at = bare(at.expression)) {
        changed.types.add(typeOf(at));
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
        inPlace(member.expression, constructing);
        const own = member.expression.kind === ts.SyntaxKind.ThisKeyword;
        if (own) seen = true;
        if (!(own && constructing) && ts.isPropertyAccessExpression(member)) changed.members.add(checker.getSymbolAtLocation(member.name));
      }
      if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)
        && (mutating.has(node.expression.name.text) || units.get(resolvedDeclaration(node))?.method?.mutates_this)) {
        inPlace(node.expression.expression, constructing);
      }
      if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
        const decl = resolvedDeclaration(node);
        const unit = decl === undefined ? called(node) : units.get(decl);
        if (unit !== undefined) changed.calls.push({ node, owner, unit });
        node.arguments?.forEach((argument, i) => {
          if (!unit?.fn.params[i]?.mutated) return;
          changedAt(argument, node, constructing);
          changed.types.add(typeOf(argument));
        });
      }
      ts.forEachChild(node, (child) => visit(child, constructing, owner));
    };
    for (const { body, owner } of code) {
      const constructing = owner !== undefined && (ts.isConstructorDeclaration(owner) || ts.isClassDeclaration(owner));
      seen = false;
      for (const node of body) visit(node, constructing, owner);
      if (!seen && units.get(owner)?.facts.thisMutated) changed.whole.add(classOf(owner));
    }
    return changed;
  }

  /** The class whose object `this` is, undefined for the `this` of an object
   * literal's method or of a function. */
  function classOf(node) {
    const home = ts.findAncestor(node, (at) => ts.isClassLike(at) || (ts.isFunctionLike(at) && !ts.isArrowFunction(at)));
    return [home, home?.parent].find((at) => at !== undefined && ts.isClassLike(at));
  }

  /** The members an expression is a part of or goes through (`items` and
   * `store` for `this.store.items`), also by way of variables. */
  function membersOf(e) {
    const out = [];
    for (let i = 0; i < 64; i++) {
      e = bare(e);
      if (ts.isPropertyAccessExpression(e)) {
        out.push(checker.getSymbolAtLocation(e.name));
        e = e.expression;
      } else if (ts.isElementAccessExpression(e)) e = e.expression;
      else if (ts.isBinaryExpression(e)) e = e.left;
      else if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) {
        e = ts.isIdentifier(e.expression.expression) && ["Object", "Array"].includes(e.expression.expression.text) && e.arguments.length > 0
          ? e.arguments[0] : e.expression.expression;
      } else if (ts.isArrayLiteralExpression(e) && e.elements.length === 1 && ts.isSpreadElement(e.elements[0])) e = e.elements[0].expression;
      else if (ts.isIdentifier(e)) {
        let decl = targetSymbol(symbolOf(e))?.valueDeclaration;
        while (decl !== undefined && ts.isBindingElement(decl)) {
          const from = decl.propertyName ?? decl.name;
          if (ts.isObjectBindingPattern(decl.parent) && ts.isIdentifier(from)) {
            out.push(checker.getPropertyOfType(checker.getTypeAtLocation(decl.parent), from.text));
          }
          decl = decl.parent.parent;
        }
        const call = decl !== undefined && ts.isParameter(decl) && isLiteral(decl.parent) ? decl.parent.parent : undefined;
        if (decl !== undefined && ts.isVariableDeclaration(decl)) {
          e = ts.isForOfStatement(decl.parent.parent) ? decl.parent.parent.expression : decl.initializer;
        } else if (call !== undefined && ts.isCallExpression(call) && ts.isPropertyAccessExpression(call.expression)) {
          e = call.expression.expression; // `this.items.forEach((item) => ..)`
        } else break;
        if (e === undefined) break;
      } else break;
    }
    return out;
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
    let decl = originOf(e)?.valueDeclaration;
    while (decl !== undefined && (ts.isBindingElement(decl) || ts.isObjectBindingPattern(decl) || ts.isArrayBindingPattern(decl))) decl = decl.parent;
    return owner?.parameters?.indexOf(decl) ?? -1;
  }

  // ----------------------------- parameters whose object no one else has

  /** Whether nothing else has the object `e` gives, nor one in it: a value
   * that is made where it stands. */
  function isAlone(e) {
    e = bare(e);
    if (ts.isSpreadElement(e)) return false;
    if (unchangeable(checker.getTypeAtLocation(e))) return true;
    if (ts.isNewExpression(e)) return (e.arguments ?? []).every(isAlone) && makesAlone(classNamed(e.expression));
    if (ts.isArrayLiteralExpression(e)) return e.elements.every(isAlone);
    return ts.isObjectLiteralExpression(e) && e.properties.every((p) => ts.isPropertyAssignment(p) && isAlone(p.initializer));
  }

  /** The class of the project a name stands for. */
  function classNamed(name) {
    const decl = targetSymbol(checker.getSymbolAtLocation(name))?.valueDeclaration;
    return decl !== undefined && ts.isClassLike(decl) && inProject(decl) ? decl : undefined;
  }
  const parentOf = (cls) => cls.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword)?.types[0]?.expression;

  /** Whether making an object of `cls` puts nothing of others in it and
   * gives it to no one: its constructor, its field initializers and the
   * functions they call name no variable from outside that holds an object,
   * and `this` only for its members. A library's class (`Map`) has what it
   * is given. */
  function makesAlone(cls) {
    if (cls === undefined) return true;
    if (!making.has(cls)) {
      making.set(cls, true); // while a class that makes one of its own is read
      making.set(cls, cls.members.every((m) => !(ts.isConstructorDeclaration(m) || ts.isPropertyDeclaration(m)) || namesNoOther(m, m))
        && (parentOf(cls) === undefined || makesAlone(classNamed(parentOf(cls)))));
    }
    return making.get(cls);
  }
  function namesNoOther(node, home) {
    if (node.kind === ts.SyntaxKind.ThisKeyword && !ts.isPropertyAccessExpression(node.parent)) return false;
    if (ts.isIdentifier(node) && isRead(node) && !(ts.isPropertyAccessExpression(node.parent) && node.parent.name === node)) {
      const decl = targetSymbol(symbolOf(node))?.valueDeclaration;
      const outside = decl !== undefined && inProject(decl) && !ts.isClassLike(decl) && ts.findAncestor(decl, (at) => at === home) === undefined;
      if (outside && functionNamed(node) === undefined && !unchangeable(checker.getTypeAtLocation(node))) return false;
    }
    const callee = ts.isCallExpression(node) ? resolvedDeclaration(node) : undefined;
    if (callee !== undefined && !ts.isClassLike(callee) && !making.has(callee)) {
      making.set(callee, true);
      making.set(callee, namesNoOther(callee, callee));
    }
    if (callee !== undefined && making.get(callee) === false) return false;
    return !ts.forEachChild(node, (child) => !namesNoOther(child, home));
  }
  const making = new Map();

  /** How the program calls its functions, read once: `calls`, the arguments
   * of every call by the function's declaration, a method's by its name (a
   * call through a parent class or an interface may run it), and `values`,
   * the functions, methods and classes' constructors that are used as
   * values, whose calls are not all seen; `anyMember` says that a member is
   * read by a name only the run knows. */
  let uses;
  function usesOfUnits() {
    if (uses !== undefined) return uses;
    uses = { calls: new Map(), values: new Set(), anyMember: false };
    const add = (key, args) => {
      if (!uses.calls.has(key)) uses.calls.set(key, []);
      uses.calls.get(key).push(args ?? []);
    };
    const visit = (node) => {
      if (ts.isNewExpression(node)) add(constructorOf(classNamed(node.expression)), node.arguments);
      else if (ts.isCallExpression(node)) {
        const callee = bare(node.expression);
        if (callee.kind === ts.SyntaxKind.SuperKeyword) add(constructorOf(classNamed(parentOf(ts.findAncestor(node, ts.isClassLike)))), node.arguments);
        else if (ts.isIdentifier(callee)) add(functionNamed(callee), node.arguments);
        else if (!isLibFile(checker.getResolvedSignature(node)?.declaration?.getSourceFile())) add(memberName(callee), node.arguments);
      }
      if (ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node)) {
        const name = memberName(node);
        if (name === undefined) uses.anyMember ||= ofAnyName(node);
        else if (!isCalled(node)) uses.values.add(name);
      } else if (ts.isBindingElement(node)) uses.values.add((node.propertyName ?? node.name).text);
      else if (ts.isIdentifier(node) && isRead(node) && !isCalled(node)) {
        uses.values.add(functionNamed(node));
        const p = node.parent;
        const made = (ts.isNewExpression(p) && p.expression === node) || ts.isExpressionWithTypeArguments(p) || ts.isPropertyAccessExpression(p);
        if (!made) uses.values.add(constructorOf(classNamed(node)));
      }
      ts.forEachChild(node, visit);
    };
    for (const { body } of code) body.forEach(visit);
    return uses;
  }
  /** `actions[name]` where that is a method of a class. */
  const ofAnyName = (e) => (checker.getTypeAtLocation(e.argumentExpression).flags & ts.TypeFlags.NumberLike) === 0
    && checker.getIndexInfoOfType(checker.getTypeAtLocation(e.expression), ts.IndexKind.String) === undefined;
  const memberName = (e) => (ts.isPropertyAccessExpression(e) ? e.name.text : e.argumentExpression?.text);
  function isCalled(e) {
    while (bare(e.parent) !== e.parent) e = e.parent;
    return ts.isCallExpression(e.parent) && e.parent.expression === e;
  }

  /** The constructor `new` of a class runs, its own or a parent's. */
  function constructorOf(cls) {
    for (let i = 0; cls !== undefined && i < 32; i++) {
      const own = cls.members.find((m) => ts.isConstructorDeclaration(m) && m.body);
      if (own !== undefined) return own;
      cls = parentOf(cls) && classNamed(parentOf(cls));
    }
    return undefined;
  }

  /** Whether only the function `owner` has the object of its parameter: every
   * call makes it for this one (`bind(new Store())`) or leaves it to a
   * default value that is made at the call (`cache = new Map()`), and the
   * function gives it to no one. It is like a variable of the unit then. */
  function hasAlone(owner, index) {
    const param = owner.parameters[index];
    if (!owned.has(param)) {
      const key = ts.isMethodDeclaration(owner) ? owner.name.text : owner;
      const { calls, values, anyMember } = usesOfUnits();
      const defaults = [];
      const collect = (name) => {
        if (!ts.isIdentifier(name)) for (const e of name.elements) if (ts.isBindingElement(e)) defaults.push(e.initializer) && collect(e.name);
      };
      collect(param.name);
      const left = param.initializer === undefined || isAlone(param.initializer);
      const given = (args) => {
        if (args.slice(0, index + 1).some(ts.isSpreadElement)) return false;
        if (param.dotDotDotToken) return args.slice(index).every(isAlone);
        // `undefined` takes the default value too.
        const e = args[index];
        return e === undefined || unchangeable(checker.getTypeAtLocation(e)) ? left : isAlone(e);
      };
      owned.set(param, key !== undefined && !ts.isAccessor(owner) && !values.has(key) && !(anyMember && ts.isMethodDeclaration(owner)) && (calls.get(key) ?? []).length > 0
        && calls.get(key).every(given) && defaults.every((e) => e === undefined || isAlone(e)) && keepsToItself(owner, index));
    }
    return owned.get(param);
  }
  const owned = new Map();

  /** Whether a function gives the object of its parameter, or a part of it,
   * to no one, and lets the variable stand for no other object: it calls its
   * methods, reads and changes its members, asks whether it is there, copies
   * it (`{ ...options }`) or passes it to a function that does no more. */
  function keepsToItself(owner, index) {
    const param = owner.parameters[index];
    if (toItself.has(param)) return toItself.get(param);
    toItself.set(param, true); // while a function that calls itself is read
    const visit = (node) => {
      if (ts.isIdentifier(node) && isRead(node) && !ts.isBindingElement(node.parent) && parameterOf(node, owner) === index && !staysAt(node)) return false;
      return !ts.forEachChild(node, (child) => !visit(child));
    };
    toItself.set(param, !(ts.isIdentifier(param.name) && ts.isParameterPropertyDeclaration(param, owner)) && visit(owner.body));
    return toItself.get(param);
  }
  const toItself = new Map();
  const ASKS = new Set([
    ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsEqualsToken, ts.SyntaxKind.EqualsEqualsToken,
    ts.SyntaxKind.ExclamationEqualsToken, ts.SyntaxKind.InKeyword, ts.SyntaxKind.InstanceOfKeyword,
  ]);

  function staysAt(name) {
    const up = (e) => {
      while (bare(e.parent) !== e.parent) e = e.parent;
      return e;
    };
    let e = up(name);
    for (let p = e.parent; p.expression === e; p = e.parent) {
      const part = ts.isPropertyAccessExpression(p) || ts.isElementAccessExpression(p)
        || (ts.isCallExpression(p) && ts.isPropertyAccessExpression(e) && GIVES.has(e.name.text) && resolvedDeclaration(p) === undefined);
      if (!part) break;
      e = up(p);
    }
    const type = checker.getTypeAtLocation(e);
    const p = e.parent;
    if (ts.isBinaryExpression(p) && p.left === e && assignments.has(p.operatorToken.kind)) {
      if (bare(e) !== name) return true;
      // `store ??= new Store()`, `store = store ?? new Store()`
      const right = bare(p.right);
      const own = ts.isBinaryExpression(right) && [ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken].includes(right.operatorToken.kind)
        && ts.isIdentifier(bare(right.left)) && symbolOf(bare(right.left)) === symbolOf(name);
      return isAlone(own ? right.right : right);
    }
    // A part that nothing changes may be a copy elsewhere.
    if (bare(e) !== name && (unchangeable(type) || signatureOf(type) !== undefined || !changes().types.has(checker.typeToString(type)))) return true;
    if (ts.isSpreadElement(p) || ts.isSpreadAssignment(p) || ts.isTemplateSpan(p) || ts.isDeleteExpression(p)) return true;
    if (ts.isForOfStatement(p) || ts.isForInStatement(p)) return p.expression === e;
    if (ts.isVariableDeclaration(p)) return true; // followed by `parameterOf`
    if (ts.isBinaryExpression(p) && [ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken].includes(p.operatorToken.kind)) {
      const to = up(p).parent;
      return p.left === e && ts.isBinaryExpression(to) && to.operatorToken.kind === ts.SyntaxKind.EqualsToken
        && ts.isIdentifier(bare(to.left)) && symbolOf(bare(to.left)) === symbolOf(name);
    }
    if (ts.isConditionalExpression(p)) return p.condition === e;
    if (ts.isBinaryExpression(p)) return ASKS.has(p.operatorToken.kind) || (p.left === e && p.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken);
    if (onlyRead(e, p)) return true;
    if (!ts.isCallExpression(p) && !ts.isNewExpression(p)) return false;
    const place = p.arguments.indexOf(e);
    const callee = resolvedDeclaration(p);
    if (callee !== undefined) return callee.parameters?.[place] !== undefined && callee.body !== undefined && keepsToItself(callee, place);
    if (!isLibFile(checker.getResolvedSignature(p)?.declaration?.getSourceFile())) return false;
    const called = ts.isPropertyAccessExpression(p.expression) ? p.expression.name.text : p.expression.text;
    return COPIES.has(called) || (called === "assign" && place > 0) || (!mutating.has(called) && unchangeable(checker.getTypeAtLocation(p)));
  }

  /** A function that stays after `owner` has returned holds what it uses. In
   * Rust that is a copy: of a parameter `owner` borrowed, of the object a
   * method runs on. Where `owner` changes the parameter later, or the class
   * changes what is used, the copy would not show it, so the conversion stops. A copy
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
        // A member is read for itself, a method is called on the object.
        const alone = type && functionNamed(p.name) === undefined && !(field.flags & (ts.SymbolFlags.Method | ts.SymbolFlags.Accessor));
        const { members, whole } = changes();
        const changing = alone ? members.has(field) || (!unchangeable(type) && whole.has(cls)) : objectsChange(cls);
        if (changing) refused ??= "it uses `this`, which changes";
      } else if (ts.isIdentifier(at) && isRead(at)) {
        const type = checker.getTypeAtLocation(at);
        const { fn } = units.get(owner);
        const index = parameterOf(at, owner);
        const param = fn.params[index];
        if (param !== undefined && !unchangeable(type) && signatureOf(type) === undefined && !hasAlone(owner, index)) {
          if (changesAfter(originOf(at), node, param.mutated)) refused ??= `it uses the parameter ${param.name}, which ${fn.name} changes`;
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

  /** Whether the object of the variable `origin` changes after `node`, a
   * call or a function that takes a copy of it: further down, in a loop
   * around both or in another function. `somewhere` says that it does change,
   * be it at a place not seen. */
  function changesAfter(origin, node, somewhere) {
    const loop = (at) => ts.isIterationStatement(at, false);
    const within = (node, outer) => ts.findAncestor(node, (at) => at === outer) !== undefined;
    const made = origin?.valueDeclaration;
    const home = ts.findAncestor(node.parent, ts.isFunctionLike);
    const after = (change) => {
      if (ts.findAncestor(change, ts.isFunctionLike) !== home || change.pos > node.end) return true;
      for (let at = node.parent; at !== undefined && at !== home; at = at.parent) {
        if (loop(at) && within(change, at) && !within(made, at)) return true;
      }
      return false;
    };
    const known = changes().places.get(origin) ?? [];
    return known.length > 0 ? known.some((change) => change !== node && after(change)) : somewhere;
  }

  /** Stops at a call that gives such a parameter an object that changes
   * afterwards. A parameter of the caller given on is one more of them. */
  function checkGiven() {
    const seen = new Set();
    for (const { unit, index } of holding) {
      const key = unit.fn.params[index];
      if (seen.has(key)) continue;
      seen.add(key);
      for (const kind of kinds.values()) if (kind.sources.has(unit) && index < kind.fn.params.length) holding.push({ unit: kind, index });
      for (const { node, owner, unit: callee } of changes().calls) {
        const argument = callee === unit ? node.arguments?.[index] : undefined;
        if (argument === undefined || unchangeable(checker.getTypeAtLocation(argument))) continue;
        const origin = originOf(argument);
        const place = parameterOf(argument, owner);
        const caller = units.get(owner);
        const own = origin?.kind === ts.SyntaxKind.ThisKeyword;
        const cls = own ? classOf(origin) : undefined;
        // Without a class, `this` is an object like any other of its type.
        const stale = cls === undefined
          ? (own ? changes().types.has(checker.typeToString(checker.getTypeAtLocation(argument)))
            : changesAfter(origin, node, caller?.fn.params[place]?.mutated === true))
          : bare(argument) === origin ? objectsChange(cls)
            : changes().whole.has(cls) || membersOf(argument).some((member) => changes().members.has(member));
        if (place >= 0 && !stale) holding.push({ unit: caller, index: place });
        if (stale) markUnsupported(node, `${CALLBACK_OUTSIDE_V1} (a function that stays uses ${excerptOf(argument)}, which changes)`);
      }
    }
  }

  return { register, called, named, literals: () => literals.values(), read, spread, finish };
}
