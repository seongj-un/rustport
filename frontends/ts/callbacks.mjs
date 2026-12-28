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

/** How many different parts of one parameter are followed through calls. */
const PARTS_FOLLOWED = 8;

/** Whether a change (its path from an object and whether it only binds the
 * end of that path anew) can be seen in the value at the path `held` by who
 * reads `used` from there. `*` in a path is any part. */
function touches({ path, anew }, held, used) {
  // `cfg.rows = []` leaves the list that was given alone.
  if (anew && path.length <= held.length && !path.includes("*") && !held.includes("*")) return false;
  const seen = [...held, ...used];
  for (let i = 0; i < Math.min(path.length, seen.length); i++) {
    if (path[i] === "*" || seen[i] === "*") return true;
    if (path[i] !== seen[i]) return false;
  }
  return true;
}

/** `units` is every function of the project by its declaration, `scan(body,
 * params)` gives a function's facts, and the rest are extract.mjs's own.
 *
 * A function type is kept as a unit: `fn.params[i].mutated` and `fn.throws`
 * say what some function of that type does, so a call through the type
 * (`entry.run(store)`) counts like a call of a function by name. */
export function functionValues({
  ts, checker, units, assignments, assignedBy, mutating, scan, bare, convertSignature, resolvedDeclaration, targetSymbol, unchangeable,
  isObject, isProjectFile, isLibFile, markUnsupported, note, excerptOf, files,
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

  /** The type of the parameter `index` of the function value `e`. */
  const takes = (e, index) => checker.getTypeOfSymbolAtLocation(signatureOf(checker.getTypeAtLocation(e)).parameters[index], e);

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

  /** The names read in each unit's code, by its declaration, and at the top
   * level of each file. */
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
    } else if (ts.isPropertyDeclaration(p) || ts.isYieldExpression(p)) {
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
      const name = ts.isFunctionDeclaration(home) ? home.name : ts.isVariableDeclaration(given) ? given.name : undefined;
      if (units.has(home)) flow.stays = true;
      else if (name !== undefined && ts.isIdentifier(name)) givenBack(flow, home, name);
      else if (ts.isCallExpression(given) && ts.isPropertyAccessExpression(given.expression)
        && ["map", "flatMap", "from"].includes(given.expression.name.text)) goesOn(flow, given); // `names.map((n) => () => ..)`
    } else if (ts.isElementAccessExpression(p)) {
      if (p.expression === e) goesOn(flow, p);
    } else if (ts.isPropertyAccessExpression(p)) {
      if (!ts.isCallExpression(p.parent) || p.parent.expression !== p) goesOn(flow, p);
      else if (GIVES.has(p.name.text)) goesOn(flow, p.parent);
      if (ts.isCallExpression(p.parent) && CALLS_ONLY.has(p.name.text) && inLibrary(p.parent)) {
        // `handlers.forEach((handler) => this.handlers.push(handler))`
        const each = p.parent.arguments[0] && bare(p.parent.arguments[0]);
        const does = each && (isLiteral(each) ? each : ts.isIdentifier(each) ? functionNamed(each) : undefined);
        const taken = does?.parameters[p.name.text.startsWith("reduce") ? 1 : 0];
        if (taken !== undefined) intoNames(flow, taken.name);
      }
    } else if (ts.isCallExpression(p) || ts.isNewExpression(p)) {
      const index = p.arguments?.indexOf(e) ?? -1;
      if (index >= 0) givenTo(flow, p, index);
    }
  }

  /** The value is an argument of `call`. */
  function givenTo(flow, call, index) {
    const decl = resolvedDeclaration(call) ?? literalCalled(call);
    const others = ts.isCallExpression(call) ? methodsBehind(checker.getResolvedSignature(call)?.declaration) : undefined;
    for (const each of new Set([decl, ...(others ?? [])])) {
      const params = each?.parameters ?? [];
      const param = params[index] ?? (params.at(-1)?.dotDotDotToken ? params.at(-1) : undefined);
      if (param === undefined) continue;
      if (ts.isIdentifier(param.name) && !ts.isParameterPropertyDeclaration(param, each)) into(flow, checker.getSymbolAtLocation(param.name));
      else if (ts.isIdentifier(param.name)) flow.stays = true;
      else intoNames(flow, param.name);
    }
    if (decl !== undefined || others !== undefined) return;
    if (!inLibrary(call)) return;
    if (ts.isNewExpression(call)) {
      if (ts.isIdentifier(call.expression) && TABLES.has(call.expression.text)) goesOn(flow, call); // `new Map([..])`
    } else if (ts.isPropertyAccessExpression(call.expression)) {
      if (call.expression.name.text === "assign" && index > 0) putInto(flow, call.arguments[0], false);
      if (PUTS.has(call.expression.name.text)) putInto(flow, call.expression.expression, false);
      else if (WRAPS.has(call.expression.name.text) && !ts.isFunctionLike(call.arguments[index])) goesOn(flow, call);
    }
  }

  /** The functions a call of `decl` may run besides it: where that is a
   * member of an interface or an abstract method, every method of the name and
   * every function written for a property of it, else the methods of the
   * classes that extend its class. */
  function methodsBehind(decl) {
    if (decl !== undefined && ts.isFunctionTypeNode(decl)) decl = decl.parent; // `on: (handler: Handler) => void`
    if (decl === undefined || !inProject(decl) || !decl.name || !ts.isIdentifier(decl.name)) return undefined;
    if (!ts.isMethodDeclaration(decl) && !ts.isMethodSignature(decl) && !ts.isPropertySignature(decl)) return undefined;
    const found = (textPlaces().get(decl.name.text) ?? []).flatMap(({ parent }) => {
      if (parent.name?.text !== decl.name.text) return [];
      if (ts.isMethodDeclaration(parent)) return [parent];
      const value = (ts.isPropertyAssignment(parent) || ts.isPropertyDeclaration(parent)) && parent.initializer && bare(parent.initializer);
      return value && isLiteral(value) ? [value] : [];
    });
    if (!ts.isMethodDeclaration(decl) || decl.body === undefined) return found;
    return found.filter((other) => other !== decl && ts.isMethodDeclaration(other) && isBelow(other.parent, decl.parent));
  }

  /** Whether a class comes from another. */
  function isBelow(cls, from) {
    for (let i = 0; i < 64 && cls !== undefined; i++) {
      if (cls === from) return true;
      const parent = cls.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword)?.types[0]?.expression;
      cls = parent && targetSymbol(checker.getSymbolAtLocation(parent))?.valueDeclaration;
    }
    return false;
  }

  /** What the function in a function `home` gives back goes to where its
   * name is called, and to those who get to call it where it stays. */
  function givenBack(flow, home, name) {
    const symbol = checker.getSymbolAtLocation(name);
    for (const place of namesAt(home)?.get(symbol) ?? []) {
      let e = place;
      while (bare(e.parent) !== e.parent) e = e.parent;
      if (ts.isCallExpression(e.parent) && e.parent.expression === e) flow.into.add(e.parent);
    }
    flow.into.add(home);
  }

  /** Every place a name is written, also as a string (`{ "add": .. }`). */
  let namesWritten;
  function textPlaces() {
    if (namesWritten === undefined) {
      namesWritten = new Map();
      const visit = (node) => {
        if (ts.isIdentifier(node) || ts.isStringLiteralLike(node)) {
          if (!namesWritten.has(node.text)) namesWritten.set(node.text, []);
          namesWritten.get(node.text).push(node);
        }
        ts.forEachChild(node, visit);
      };
      files.forEach(visit);
    }
    return namesWritten;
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
    const at = owner ?? body[0]?.getSourceFile();
    const known = namesOf.get(at) ?? new Map(); // a file's top level is read in parts
    for (const [symbol, places] of names) known.set(symbol, [...(known.get(symbol) ?? []), ...places]);
    if (at !== undefined) namesOf.set(at, known);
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

  /** The method an interface asks for and those of the classes behind it
   * (issue #157) take a function alike: kept by all where one keeps it. */
  function takeAlike(signature, methods) {
    const all = [signature, ...methods].map((decl) => units.get(decl));
    units.get(signature).fn.params.forEach((_, index) => {
      const having = all.filter(({ fn }) => fn.params[index] !== undefined);
      const passed = having.map((unit) => ({ unit, index }));
      for (const { fn } of having) {
        const param = fn.params[index];
        if (isFunction(param.ty) && !param.rest) held.push({ param, where: { kept: false, passed } });
      }
    });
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
   * an object that is changed in place, by symbol, `assigned`, the former
   * alone, `inside`, the changes (`touches`) in the latter, `whole`, the
   * classes with a method that changes its object where no member is seen,
   * `types`, the types of the objects, arrays and maps changed in place,
   * `places`, the changes by the variable they start at, and `read`, every
   * expression changed. `calls` is every call of a unit, by the unit. */
  let changed;
  function changes() {
    if (changed !== undefined) return changed;
    changed = { members: new Set(), assigned: new Set(), inside: new Map(), whole: new Set(), types: new Set(), places: new Map(), read: [], calls: new Map() };
    let seen = false;
    const changedAt = (e, node, making, part = [], anew = false) => {
      const { origin, path } = rootOf(e);
      for (const { member, path: from } of membersOf(e)) {
        if (member !== undefined && !(making && origin?.kind === ts.SyntaxKind.ThisKeyword)) {
          changed.members.add(member);
          push(changed.inside, member, { path: [...from, ...part], anew });
        }
        seen = true;
      }
      push(changed.places, origin, { node, path: [...path, ...part], anew });
      changed.read.push({ e, node, part, anew });
    };
    const typeOf = (e) => checker.typeToString(checker.getTypeAtLocation(e));
    const inPlace = (e, making, part, anew) => {
      changedAt(e, e, making, part, anew);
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
      for (const each of [...assignedBy(node)].map(bare)) { // also `[cfg.n] = [1]`
        if (ts.isPropertyAccessExpression(each) || ts.isElementAccessExpression(each)) {
          changed.read.push({ e: each.expression, node, part: [stepOf(each, accessors())], anew: true });
        }
      }
      const member = target && bare(target);
      if (member && (ts.isPropertyAccessExpression(member) || ts.isElementAccessExpression(member))) {
        inPlace(member.expression, constructing, [stepOf(member, accessors())], true);
        const own = member.expression.kind === ts.SyntaxKind.ThisKeyword;
        if (own) seen = true;
        // One of an `any` has no symbol: that says nothing about a class.
        const named = memberAt(member) && checker.getSymbolAtLocation(memberAt(member));
        if (named !== undefined && !(own && constructing)) {
          changed.members.add(named);
          changed.assigned.add(named);
        }
      }
      if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)
        && (mutating.has(node.expression.name.text) || units.get(resolvedDeclaration(node))?.method?.mutates_this)) {
        inPlace(node.expression.expression, constructing);
      }
      if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
        const decl = resolvedDeclaration(node);
        const unit = decl === undefined ? called(node) : units.get(decl);
        if (unit !== undefined) push(changed.calls, unit, { node, owner });
        else if (node.arguments?.some((argument) => ts.isIdentifier(argument) && changesWhatItGets(argument))) {
          changed.read.push({ e: node, node, part: ["*"], anew: false }); // `cfg.rows.forEach(mark)`
        } else if (inLibrary(node) && ts.isPropertyAccessExpression(node.expression) && node.expression.name.text === "assign" && node.arguments.length > 0) {
          changed.read.push({ e: node.arguments[0], node, part: ["*"], anew: false }); // `Object.assign(cfg.page, more)`
        }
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

  const push = (map, key, value) => {
    if (!map.has(key)) map.set(key, []);
    map.get(key).push(value);
  };
  /** Whether the function a name stands for changes something it is given. */
  function changesWhatItGets(name) {
    const fn = functionNamed(name);
    return ((fn && unitOf(fn)) ?? named(name))?.fn.params.some((param) => param.mutated) ?? false;
  }

  /** The class whose object `this` is, undefined for the `this` of an object
   * literal's method or of a function. */
  function classOf(node) {
    const home = ts.findAncestor(node, (at) => ts.isClassLike(at) || (ts.isFunctionLike(at) && !ts.isArrowFunction(at)));
    return [home, home?.parent].find((at) => at !== undefined && ts.isClassLike(at));
  }

  /** The names of the methods of the project, and of its accessors: `total`
   * of `shop.total` may be made of all of `shop`. */
  let withCode;
  function methodNames() {
    if (withCode === undefined) {
      withCode = { all: new Set(), accessors: new Set() };
      const visit = (node) => {
        const accessor = ts.isGetAccessorDeclaration(node) || ts.isSetAccessorDeclaration(node);
        if ((accessor || ts.isMethodDeclaration(node)) && !ts.isComputedPropertyName(node.name)) {
          withCode.all.add(node.name.text);
          if (accessor) withCode.accessors.add(node.name.text);
        }
        ts.forEachChild(node, visit);
      };
      files.forEach(visit);
    }
    return withCode;
  }
  const accessors = () => methodNames().accessors;

  /** The name of the member an expression reads: `rows` in `cfg.rows` and
   * `cfg["rows"]`; undefined for an element. */
  const memberAt = (e) => (ts.isPropertyAccessExpression(e) ? e.name
    : ts.isElementAccessExpression(e) && ts.isStringLiteralLike(e.argumentExpression) ? e.argumentExpression : undefined);
  /** What a member or an element adds to a path: the member's name, or `*`,
   * any part: an element, or a member named like one of `whole`, which may
   * use all of the object. */
  function stepOf(e, whole = methodNames().all) {
    const name = memberAt(e)?.text;
    return name === undefined || whole.has(name) ? "*" : name;
  }
  /** The same for a name in a pattern (`{ rows }`, `{ rows: own }`). */
  function stepInto(part, whole = methodNames().all) {
    const from = part.propertyName ?? part.name;
    const named = ts.isObjectBindingPattern(part.parent) && !part.dotDotDotToken && (ts.isIdentifier(from) || ts.isStringLiteral(from));
    return named && !whole.has(from.text) ? from.text : "*";
  }

  /** The members an expression is a part of or goes through (`items` and
   * `store` for `this.store.items`), also by way of variables, each with the
   * path from there to the expression. */
  function membersOf(e) {
    const out = [];
    let path = [];
    const any = (next) => {
      path = ["*", ...path];
      return next;
    };
    for (let i = 0; i < 64; i++) {
      e = bare(e);
      if (memberAt(e) !== undefined) {
        out.push({ member: checker.getSymbolAtLocation(memberAt(e)), path });
        path = [stepOf(e), ...path];
        e = e.expression;
      } else if (ts.isElementAccessExpression(e)) e = any(e.expression);
      else if (ts.isBinaryExpression(e)) e = e.left;
      else if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) {
        e = any(ts.isIdentifier(e.expression.expression) && ["Object", "Array"].includes(e.expression.expression.text) && e.arguments.length > 0
          ? e.arguments[0] : e.expression.expression);
      } else if (ts.isArrayLiteralExpression(e) && e.elements.length === 1 && ts.isSpreadElement(e.elements[0])) e = any(e.elements[0].expression);
      else if (ts.isIdentifier(e)) {
        let decl = targetSymbol(symbolOf(e))?.valueDeclaration;
        while (decl !== undefined && ts.isBindingElement(decl)) {
          const from = decl.propertyName ?? decl.name;
          if (ts.isObjectBindingPattern(decl.parent) && ts.isIdentifier(from)) {
            out.push({ member: checker.getPropertyOfType(checker.getTypeAtLocation(decl.parent), from.text), path });
          }
          path = [stepInto(decl), ...path];
          decl = decl.parent.parent;
        }
        const call = decl !== undefined && ts.isParameter(decl) && isLiteral(decl.parent) ? decl.parent.parent : undefined;
        if (decl !== undefined && ts.isVariableDeclaration(decl)) {
          e = ts.isForOfStatement(decl.parent.parent) ? any(decl.parent.parent.expression) : decl.initializer;
        } else if (call !== undefined && ts.isCallExpression(call) && ts.isPropertyAccessExpression(call.expression)) {
          e = any(call.expression.expression); // `this.items.forEach((item) => ..)`
        } else break;
        if (e === undefined) break;
      } else break;
    }
    return out;
  }

  /** Whether objects of a class change after they are made. */
  const objectsChange = (cls) => cls.members.some((m) => units.get(m)?.method?.mutates_this === true
    || (ts.isPropertyDeclaration(m) && changes().members.has(checker.getSymbolAtLocation(m.name))));

  /** What an expression is, or is a part of, `origin`: a variable (`store`
   * for `store.items`, also through `const { items } = store`), by its
   * symbol, else the expression it starts with (`this`). `path` is the way
   * from there. */
  function rootOf(e) {
    let path = [];
    for (let i = 0; ; i++) {
      e = bare(e);
      while (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
        path = [stepOf(e), ...path];
        e = bare(e.expression);
      }
      if (!ts.isIdentifier(e)) return { origin: e, path };
      const symbol = targetSymbol(symbolOf(e));
      const { decl, steps } = declared(symbol);
      const from = decl !== undefined && ts.isVariableDeclaration(decl) && decl.initializer && bare(decl.initializer);
      const part = from && (ts.isIdentifier(from) || ts.isPropertyAccessExpression(from) || ts.isElementAccessExpression(from)
        || from.kind === ts.SyntaxKind.ThisKeyword);
      if (!part || i === 16) return { origin: symbol, path };
      path = [...steps, ...path];
      e = from;
    }
  }
  const originOf = (e) => rootOf(e).origin;

  /** The variable or parameter a name is declared in, and the way from its
   * value to the name's (`["rows"]` for `const { rows } = cfg`). */
  function declared(symbol) {
    let decl = symbol?.valueDeclaration;
    const steps = [];
    while (decl !== undefined && ts.isBindingElement(decl)) {
      steps.unshift(stepInto(decl));
      decl = decl.parent.parent;
    }
    return { decl, steps };
  }

  /** The paths the code uses of the value of a name: `rows` for
   * `cfg.rows.push(x)`, nothing for `cfg` alone or `cfg.show()`, one for each
   * name in `const { rows, name } = cfg`. */
  function usesOf(name) {
    const path = [];
    for (let e = name; ;) {
      while (bare(e.parent) !== e.parent) e = e.parent;
      const p = e.parent;
      if (ts.isVariableDeclaration(p) && p.initializer === e && ts.isObjectBindingPattern(p.name) && p.name.elements.length > 0) {
        return p.name.elements.map((part) => [...path, stepInto(part, new Set())]);
      }
      const member = p.expression === e ? memberAt(p) : undefined;
      let whole = p;
      while (bare(whole.parent) !== whole.parent) whole = whole.parent;
      if (member === undefined || (ts.isCallExpression(whole.parent) && whole.parent.expression === whole)) return [path];
      path.push(member.text);
      e = p;
    }
  }

  /** `uses` of a value of `type`, up to a method, an accessor or a function
   * in a field, which may use all of the object. */
  function usesIn(type, uses) {
    const out = [];
    for (const step of uses) {
      const known = type !== undefined && (type.flags & ts.TypeFlags.Any) === 0;
      const member = known ? checker.getPropertyOfType(checker.getNonNullableType(type), step) : undefined;
      const code = known ? member?.declarations?.some((d) => ts.isAccessor(d) || ts.isMethodDeclaration(d) || ts.isMethodSignature(d)) : methodNames().all.has(step);
      type = member && checker.getTypeOfSymbol(member);
      if (code || step === "*" || signatureOf(type) !== undefined) return [...out, "*"];
      out.push(step);
    }
    return out;
  }

  /** The place of the parameter of `owner` an expression is or is a part
   * of, else -1. */
  function parameterOf(e, owner) {
    let decl = originOf(e)?.valueDeclaration;
    while (decl !== undefined && (ts.isBindingElement(decl) || ts.isObjectBindingPattern(decl) || ts.isArrayBindingPattern(decl))) decl = decl.parent;
    return owner?.parameters?.indexOf(decl) ?? -1;
  }

  /** A function that stays after `owner` has returned holds what it uses. In
   * Rust that is a copy: of a parameter `owner` borrowed, of the object a
   * method runs on. Where `owner` changes the parameter later, or the class
   * changes what is used, the copy would not show it, so the conversion stops.
   * An object by its interface (`isObject`, issue #157) is the same one there,
   * no copy. A copy of a parameter whose type the program changes elsewhere is
   * noted; `checkGiven` looks at what calls give the parameter. */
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
        const { members, assigned, whole } = changes();
        const known = alone && isObject(type) ? assigned : members;
        const changing = alone ? known.has(field) || (!unchangeable(type) && whole.has(cls)) : objectsChange(cls);
        if (changing) refused ??= "it uses `this`, which changes";
      } else if (ts.isIdentifier(at) && isRead(at)) {
        const type = checker.getTypeAtLocation(at);
        const { fn } = units.get(owner);
        const index = parameterOf(at, owner);
        const param = fn.params[index];
        if (param !== undefined && !unchangeable(type) && signatureOf(type) === undefined && !isObject(type)) {
          const { origin, path } = rootOf(at);
          const uses = usesOf(at).map((use) => usesIn(type, use));
          // An object of an interface may be of a class with an accessor.
          const all = (use) => use.map((step) => (methodNames().all.has(step) ? "*" : step));
          if (uses.some((use) => changesAfter(origin, node, param.mutated, path, all(use)))) refused ??= `it uses the parameter ${param.name}, which ${fn.name} changes`;
          else for (const use of uses) holding.push({ unit: units.get(owner), index, uses: [...declared(origin).steps, ...path, ...use] });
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

  /** The parameters that kept functions hold a copy of, and the path they
   * use of it. */
  const holding = [];

  /** Whether the object of the variable `origin` changes after `node`, a
   * call or a function that takes a copy of what is at the path `held` of it
   * and uses `uses` of that: further down, in a loop around both or in
   * another function. `somewhere` says that it does change, be it at a place
   * not seen. */
  function changesAfter(origin, node, somewhere, held, uses) {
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
    if (known.length === 0) return somewhere;
    const late = (change) => change.node !== node && after(change.node);
    const seen = (places) => places.some((change) => touches(change, held, uses) && late(change));
    // Where only another part changes: does this one, by another name?
    return seen(known) || (known.some(late) && seen(through().get(origin) ?? []));
  }

  /** `places` by every variable a changed value may come from (`for (const
   * row of cfg.rows) row.n = 1`), read when it is asked for. */
  let changedThrough;
  function through() {
    if (changedThrough !== undefined) return changedThrough;
    changedThrough = new Map();
    const assigned = new Map();
    const visit = (node) => {
      if (ts.isBinaryExpression(node) && assignments.has(node.operatorToken.kind) && ts.isIdentifier(node.left)) {
        push(assigned, targetSymbol(symbolOf(node.left)), node.right);
      }
      ts.forEachChild(node, visit);
    };
    for (const { body } of code) body.forEach(visit);
    /** Every variable the value of an expression may come from: `{ origin,
     * path }`. Those of a variable are found once, with `met`, the variables
     * on the way: one met again by another path is any part, and then done. */
    const sources = new Map();
    const from = (first, met) => {
      const out = [];
      const work = [{ e: first, path: [] }];
      for (const { e: written, path } of work) {
        const e = bare(written);
        if (ts.isPropertyAccessExpression(e)) work.push({ e: e.expression, path: [stepOf(e), ...path] });
        else if (ts.isConditionalExpression(e)) work.push({ e: e.whenTrue, path }, { e: e.whenFalse, path });
        else if (ts.isBinaryExpression(e)) work.push({ e: e.left, path }, { e: e.right, path });
        else if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) {
          for (const each of [e.expression.expression, ...e.arguments]) work.push({ e: each, path: ["*", ...path] });
        } else if (!ts.isIdentifier(e)) {
          if (!ts.isFunctionLike(e)) ts.forEachChild(e, (child) => { if (!ts.isTypeNode(child)) work.push({ e: child, path: ["*", ...path] }); });
        } else {
          const symbol = targetSymbol(symbolOf(e));
          if (symbol === undefined) continue;
          if (met === undefined) {
            if (!sources.has(symbol)) sources.set(symbol, from(e, new Map()));
            for (const { origin, path: way } of sources.get(symbol)) out.push({ origin, path: [...way, ...path] });
            continue;
          }
          const before = met.get(symbol);
          if (before?.[0] === "*" || before?.join() === path.join()) continue;
          const way = before === undefined ? path : ["*"];
          met.set(symbol, way);
          const { origin, path: start } = rootOf(e);
          out.push({ origin, path: [...start, ...way] });
          const { decl, steps } = declared(symbol);
          for (const each of assigned.get(symbol) ?? []) work.push({ e: each, path: way });
          if (decl === undefined) continue;
          if (ts.isVariableDeclaration(decl) && ts.isForOfStatement(decl.parent.parent)) {
            work.push({ e: decl.parent.parent.expression, path: ["*", ...way] });
          } else if (ts.isVariableDeclaration(decl) && decl.initializer) work.push({ e: decl.initializer, path: [...steps, ...way] });
          else if (ts.isParameter(decl) && isLiteral(decl.parent) && ts.isCallExpression(decl.parent.parent)) {
            work.push({ e: decl.parent.parent, path: ["*"] }); // `cfg.rows.forEach((row) => ..)`
          }
        }
      }
      return out;
    };
    for (const { e, node, part, anew } of changes().read) {
      for (const { origin, path } of from(e)) push(changedThrough, origin, { node, path: [...path, ...part], anew });
    }
    return changedThrough;
  }

  /** The property `name` of a class where it is one: read for itself. */
  function alone(cls, name) {
    const member = cls.members.find((m) => ts.isPropertyDeclaration(m) && m.name.getText() === name);
    return member && checker.getSymbolAtLocation(member.name);
  }

  /** Stops at a call that gives such a parameter an object that changes
   * afterwards. A parameter of the caller given on is one more of them. */
  function checkGiven() {
    const seen = new Map();
    for (const { unit, index, uses: asked } of holding) {
      const key = unit.fn.params[index];
      const known = seen.get(key) ?? [];
      if (known.some((path) => path.every((step, i) => step === asked[i]))) continue; // looked at, or as a part of what was
      const uses = known.length === PARTS_FOLLOWED ? [] : asked;
      seen.set(key, [...known, uses]);
      for (const kind of kinds.values()) if (kind.sources.has(unit) && index < kind.fn.params.length) holding.push({ unit: kind, index, uses });
      for (const { node, owner } of changes().calls.get(unit) ?? []) {
        const argument = node.arguments?.[index];
        if (argument === undefined || unchangeable(checker.getTypeAtLocation(argument))) continue;
        const { origin, path: held } = rootOf(argument);
        const used = usesIn(checker.getTypeAtLocation(argument), uses);
        const place = parameterOf(argument, owner);
        const caller = units.get(owner);
        const own = origin?.kind === ts.SyntaxKind.ThisKeyword;
        const cls = own ? classOf(origin) : undefined;
        // Without a class, `this` is an object like any other of its type.
        const type = checker.getTypeAtLocation(argument);
        const untyped = own && cls === undefined && (type.flags & ts.TypeFlags.Any) !== 0;
        if (untyped) note(node, excerptOf(argument));
        const stale = cls === undefined
          ? (own ? !untyped && changes().types.has(checker.typeToString(type))
            : changesAfter(origin, node, caller?.fn.params[place]?.mutated === true, held, used))
          : bare(argument) === origin ? (alone(cls, used[0]) ? changes().whole.has(cls) || changes().members.has(alone(cls, used[0])) : objectsChange(cls))
            : changes().whole.has(cls) || membersOf(argument).some(({ member, path }) => (changes().inside.get(member) ?? []).some((change) => touches(change, path, used)));
        if (place >= 0 && !stale) holding.push({ unit: caller, index: place, uses: [...declared(origin).steps, ...held, ...used] });
        if (stale) markUnsupported(node, `${CALLBACK_OUTSIDE_V1} (a function that stays uses ${excerptOf(argument)}, which changes)`);
      }
    }
  }

  return { register, called, named, takes, literals: () => literals.values(), read, takeAlike, spread, finish };
}
