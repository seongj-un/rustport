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

/** How many different parts of one parameter are followed through calls, and
 * of what one variable holds. */
const PARTS_FOLLOWED = 8;
const PARTS_OF_A_NAME = 64;

/** How many steps of a path are kept: what is further down counts as all of
 * the part there. */
const PATH_STEPS = 8;
const cut = (path) => (path.length > PATH_STEPS ? path.slice(0, PATH_STEPS) : path);
/** A change at the end of `path` (`touches`): `anew` binds it to another
 * value, `own` changes which members it has and leaves each of them alone
 * (`rows.push(row)`); neither may be any change of what is there. */
const changeAt = (path, { anew = false, own = false }) => ({ path: cut(path), anew: anew && path.length <= PATH_STEPS, own: own && path.length <= PATH_STEPS });
const ALL_OF_IT = { path: [], anew: false, own: false };
const ITS_MEMBERS = { path: [], anew: false, own: true };

/** The change `change` of a value that `path` leads to, as one of what it
 * leads there from. `fresh`: the value is a new list or object of what is
 * there (`[...rows]`), so what members it has is no matter of `rows`:
 * undefined. */
function carried({ path, fresh }, change) {
  if (fresh && (change.own ? change.path.length === 0 : change.anew && change.path.length === 1)) return undefined;
  return path === undefined ? ALL_OF_IT : changeAt([...path, ...change.path], change);
}

/** Whether whoever sees the change `other` sees `change` too. */
function covers(change, other) {
  if (change.own && (other.own ? 0 : other.anew ? 1 : -1) !== other.path.length - change.path.length) return false;
  for (let i = 0; i < change.path.length; i++) {
    if (change.path[i] === "*") return true;
    if (change.path[i] !== other.path[i]) return false;
  }
  return !change.anew || (other.anew && change.path.length === other.path.length);
}

/** What changes at each of some places: a change at one is a change at those
 * `follow(place)` gives, `{ place, path, fresh }` (`carried`), `path` the way
 * from there (undefined where the part is not known). A change is followed
 * once from a place, so a chain of variables is walked once, however many of
 * them are changed. */
class Changes {
  constructor(follow, most) {
    this.follow = follow;
    this.most = most;
    this.found = new Map();
    this.fresh = new Map(); // by the place, what is still to be followed
  }

  add(place, change) {
    if (change === undefined) return;
    let known = this.found.get(place) ?? [];
    if (known.some((each) => covers(each, change))) return;
    known = [...known.filter((each) => !covers(change, each)), change];
    let fresh = [...this.fresh.get(place) ?? [], change];
    const most = this.most(place);
    if (known.length > most) { // the members alone, else all of it
      const members = new Set(known.filter((each) => each.path.length > 0).map((each) => each.path[0]));
      known = members.size > most ? [ALL_OF_IT]
        : [...known.filter((each) => each.path.length === 0), ...[...members].map((step) => changeAt([step], {}))];
      fresh = known;
    }
    this.found.set(place, known);
    this.fresh.set(place, fresh);
  }

  spread() {
    for (const [place, changes] of this.fresh) {
      this.fresh.delete(place);
      for (const taker of this.follow(place)) for (const change of changes) this.add(taker.place, carried(taker, change));
    }
  }
}

/** Whether a change (`changeAt`, its path from an object) can be seen in the
 * value at the path `held` by who reads `used` from there. `*` in a path is
 * any part. */
function touches({ path, anew, own }, held, used) {
  // `cfg.rows = []` leaves the list that was given alone.
  if (anew && path.length <= held.length && !path.includes("*") && !held.includes("*")) return false;
  // `cfg.rows.push(row)` does so for each row that was given.
  if (own && path.length < held.length && !path.includes("*")) return false;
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
  ts, checker, units, assignments, assignedBy, mutating, scan, bare, convertSignature, resolvedDeclaration, targetSymbol, unchangeable, parentClass,
  isObject, isProjectFile, isLibFile, libraryCall, markUnsupported, note, excerptOf, order, files,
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
  const kindAt = (e) => kindOf(signatureOf(ts.isMethodDeclaration(e) ? askedOf(e) : checker.getContextualType(e)) ?? signatureOf(checker.getTypeAtLocation(e)));
  /** The type a method of an object literal is given to: it may take less
   * than is asked for (`{ run(store) { .. } }` for `run: (store, args) => ..`). */
  function askedOf(method) {
    const type = checker.getContextualType(method.parent);
    const own = checker.getSymbolAtLocation(method.name);
    const asked = type && own && checker.getPropertyOfType(checker.getNonNullableType(type), own.name);
    return asked && checker.getTypeOfSymbol(asked);
  }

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
  const WRAPS = new Set(["concat", "with", "of", "from", "freeze", "seal", "values", "entries", "fromEntries"]);
  const GIVES = new Set([
    "get", "at", "pop", "shift", "find", "findLast", "values", "entries", "slice", "concat", "with", "filter", "sort",
    "toSorted", "reverse", "toReversed", "bind",
  ]);
  const TABLES = new Set(["Map", "Set", "Array", "WeakMap", "WeakSet"]);
  /** Those that give their object itself, and those that give a new list or
   * object of what is in what they get. */
  const SAME = new Set(["sort", "reverse", "fill", "copyWithin", "set", "add"]);
  const MAKES = new Set([
    "filter", "map", "flatMap", "flat", "slice", "splice", "concat", "with", "toSorted", "toReversed", "toSpliced", "keys", "values",
    "entries", "from", "of", "fromEntries", "structuredClone",
  ]);
  /** The methods of `process` that keep a function until the program ends or
   * gets a signal. */
  const LISTENS = new Set(["on", "once", "addListener", "prependListener", "prependOnceListener"]);
  const inLibrary = (call) => isLibFile(checker.getResolvedSignature(call)?.declaration?.getSourceFile());
  const methodOf = (call) => (ts.isPropertyAccessExpression(call.expression) ? call.expression.name.text : ts.isIdentifier(call.expression) ? call.expression.text : undefined);
  /** Whether the expression `e` makes a new list or object without code of
   * its own, which might change what is in it. */
  const isMade = (e) => ts.isArrayLiteralExpression(e)
    || (ts.isObjectLiteralExpression(e) && e.properties.every((p) => !ts.isAccessor(p) && !ts.isMethodDeclaration(p)))
    || (ts.isNewExpression(e) && TABLES.has(methodOf(e)) && inLibrary(e))
    || (ts.isCallExpression(e) && MAKES.has(methodOf(e)) && inLibrary(e));
  /** Whether what a variable holds is put into something else, or given to a
   * function that may do so: a new list is then no longer its own alone. */
  const stored = new Map();
  function isStored(symbol) {
    if (!stored.has(symbol)) {
      const decl = symbol.valueDeclaration;
      stored.set(symbol, decl === undefined || (namesAt(decl)?.get(symbol) ?? []).some((name) => {
        let e = name;
        while (bare(e.parent) !== e.parent || ts.isConditionalExpression(e.parent) || (ts.isBinaryExpression(e.parent) && !assignments.has(e.parent.operatorToken.kind))) e = e.parent;
        const p = e.parent;
        if (ts.isBinaryExpression(p)) return p.right === e;
        if (ts.isCallExpression(p) || ts.isNewExpression(p)) return p.expression !== e && (!inLibrary(p) || PUTS.has(methodOf(p)));
        return ts.isVariableDeclaration(p) || ts.isPropertyAssignment(p) || ts.isShorthandPropertyAssignment(p) || ts.isArrayLiteralExpression(p) || ts.isPropertyDeclaration(p);
      }));
    }
    return stored.get(symbol);
  }
  /** `rest` of `const [first, ...rest] = rows`. */
  const isRest = (decl) => decl !== undefined && ts.isBindingElement(decl) && decl.dotDotDotToken !== undefined;
  const givesItself = (e) => ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression) && SAME.has(methodOf(e)) && inLibrary(e);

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
    if (ts.isPropertyAccessExpression(call.expression) && LISTENS.has(call.expression.name.text) && isProcess(call.expression.expression)) flow.stays = true;
    if (!inLibrary(call)) return;
    if (ts.isNewExpression(call)) {
      if (ts.isIdentifier(call.expression) && TABLES.has(call.expression.text)) goesOn(flow, call); // `new Map([..])`
    } else if (libraryCall(call).name === "Object.assign") {
      const [target] = libraryCall(call).args;
      if (target !== undefined && call.arguments[index] !== target) putInto(flow, target, false);
      goesOn(flow, call);
    } else if (ts.isPropertyAccessExpression(call.expression)) {
      if (PUTS.has(call.expression.name.text)) putInto(flow, call.expression.expression, false);
      else if (WRAPS.has(call.expression.name.text) && !ts.isFunctionLike(call.arguments[index])) goesOn(flow, call);
    }
  }

  /** Whether `e` is Node's `process`, by whatever name. */
  function isProcess(e) {
    const { symbol } = checker.getTypeAtLocation(e);
    return symbol?.name === "Process" && !symbol.declarations?.some(inProject);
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

  /** Those of `holders` whose values stay, over every step, or get to where
   * else `ends` tells of a flow. */
  function staying(holders, ends = (flow) => flow.stays) {
    const from = new Map();
    const all = new Set(holders);
    for (const holder of all) {
      for (const next of flowOf(holder).into) {
        all.add(next);
        if (!from.has(next)) from.set(next, []);
        from.get(next).push(holder);
      }
    }
    const stay = new Set([...all].filter((holder) => ends(flowOf(holder))));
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
  /** The functions written in the units, and in other functions, blocks and
   * loops at the top of a module: `{ node, owner }`, `owner` the declaration
   * of the unit they are in. */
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
    const isInside = (node) => owner !== undefined || ts.findAncestor(node.parent, (at) => isLiteral(at) || ts.isBlock(at) || ts.isForOfStatement(at)) !== undefined;
    const visit = (node) => {
      if (ts.isTypeNode(node)) return;
      if (isLiteral(node)) {
        const kind = ts.isFunctionDeclaration(node) ? undefined : kindAt(node);
        kind?.sources.add(unitOf(node));
        if (isInside(node)) made.push({ node, owner });
      } else if (isInside(node) && binds(node)) {
        made.push({ node, owner });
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

  /** Whether `node` is `this.add.bind(this)`, a function that holds the object
   * it is given as one written there does. Not in `this.add =
   * this.add.bind(this)`, which leaves the method what it is. */
  function binds(node) {
    if (!ts.isCallExpression(node) || !ts.isPropertyAccessExpression(node.expression) || node.expression.name.text !== "bind") return false;
    const of = bare(node.expression.expression);
    const { parent } = node;
    const isItself = ts.isPropertyAccessExpression(of) && ts.isBinaryExpression(parent) && ts.isPropertyAccessExpression(parent.left)
      && checker.getSymbolAtLocation(parent.left.name) === checker.getSymbolAtLocation(of.name);
    return !isItself && signatureOf(checker.getTypeAtLocation(of)) !== undefined;
  }

  const behind = new Map();
  /** The method an interface asks for and those of the classes behind it
   * (issue #157) take a function alike: kept by all where one keeps it. */
  function takeAlike(signature, methods) {
    behind.set(units.get(signature), methods.map((decl) => units.get(decl)));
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
    const isTaken = ({ valueDeclaration: decl }) => decl !== undefined && ts.isParameter(decl) && (units.has(decl.parent) || !isLiteral(decl.parent));
    given = staying(literals.keys(), (flow) => flow.stays || [...flow.into].some(isTaken));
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
   * expression changed, `making` in the constructor. `calls` is every call of
   * a unit, by the unit, and `anyTime` the changes at a place that only makes
   * the function that does them (`cfg.add.bind(cfg)`). */
  let changed;
  function changes() {
    if (changed !== undefined) return changed;
    changed = { members: new Set(), assigned: new Set(), inside: new Map(), whole: new Set(), types: new Set(), places: new Map(), read: [], calls: new Map(), anyTime: new Set() };
    let seen = false;
    const changedAt = (e, node, making, parts = [ALL_OF_IT]) => {
      const { origin, path } = rootOf(e);
      const members = membersOf(e);
      if (members.length > 0) seen = true;
      for (const part of parts) {
        for (const { member, ...from } of members) {
          const change = carried(from, part);
          if (member === undefined || change === undefined || (making && origin?.kind === ts.SyntaxKind.ThisKeyword)) continue;
          changed.members.add(member);
          push(changed.inside, member, change);
        }
        push(changed.places, origin, { node, ...carried({ path }, part) });
        changed.read.push({ e, node, part: part.path, anew: part.anew, own: part.own, making });
      }
    };
    // The calls that change what they are given, looked at when it is known
    // which parts of it: `{ e, node, making, unit, who }`.
    const given = [];
    const typeOf = (e) => checker.typeToString(checker.getTypeAtLocation(e));
    const typesOf = (e) => {
      for (let at = bare(e); at.kind !== ts.SyntaxKind.ThisKeyword || classOf(at) === undefined; at = bare(at.expression)) {
        changed.types.add(typeOf(at));
        if (!ts.isPropertyAccessExpression(at) && !ts.isElementAccessExpression(at) && !ts.isCallExpression(at)) return;
      }
    };
    const visit = (node, making, owner) => {
      const constructing = making && !ts.isFunctionLike(node);
      const assigned = new Set([...assignedBy(node)].map(bare)); // also `[cfg.n] = [1]`
      if (ts.isDeleteExpression(node)) assigned.add(bare(node.expression));
      for (const member of assigned) {
        if (!ts.isPropertyAccessExpression(member) && !ts.isElementAccessExpression(member)) continue;
        changedAt(member.expression, member.expression, constructing, [isSlot(member) ? ITS_MEMBERS : changeAt([stepOf(member, accessors())], { anew: true })]);
        typesOf(member.expression);
        const own = member.expression.kind === ts.SyntaxKind.ThisKeyword;
        if (own) seen = true;
        // One of an `any` has no symbol: that says nothing about a class.
        const named = memberAt(member) && checker.getSymbolAtLocation(memberAt(member));
        if (named !== undefined && !(own && constructing)) {
          changed.members.add(named);
          changed.assigned.add(named);
        }
      }
      const callees = unitsOf(node);
      const asked = ts.isCallExpression(node) ? memberAt(node.expression)?.text : undefined;
      if (asked !== undefined) {
        const on = node.expression.expression;
        const changing = callees.filter(({ method }) => method?.mutates_this);
        for (const unit of changing) given.push({ unit, who: "this", e: on, node: on, making: constructing });
        if (changing.length === 0 && mutating.has(asked)) changedAt(on, on, constructing, inLibrary(node) ? [ITS_MEMBERS] : undefined);
        if (changing.length > 0 || mutating.has(asked)) typesOf(on);
        const lent = lentBy(node);
        if (lent?.isKept) changed.anyTime.add(node);
        const lends = lent === undefined ? [] : [...(lent.unit.method?.mutates_this ? [["this", lent.on]] : []), ...lent.args.map((e, i) => [i, e]).filter(([i]) => lent.unit.fn.params[i]?.mutated)];
        for (const [who, e] of lends) {
          given.push({ unit: lent.unit, who, e, node, making: constructing });
          typesOf(e);
        }
        const { name, args } = libraryCall(node);
        if (SETS_A_MEMBER.has(name) && args.length > 1) {
          const type = checker.getTypeAtLocation(args[0]);
          const key = ts.isStringLiteralLike(args[1]) ? args[1].text : undefined;
          const member = key && checker.getPropertyOfType(type, key);
          changedAt(args[0], node, constructing, [changeAt([key === undefined || mayRun(type, key, accessors()) ? "*" : key], { anew: true })]);
          typesOf(args[0]);
          if (member && !(constructing && bare(args[0]).kind === ts.SyntaxKind.ThisKeyword)) {
            changed.members.add(member);
            changed.assigned.add(member);
          }
        }
      }
      if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
        for (const unit of callees) push(changed.calls, unit, { node, owner });
        if (callees.length === 0 && node.arguments?.some(changesWhatItGets)) {
          changed.read.push({ e: node, node, part: ["*"], anew: false, own: false, making: constructing }); // `cfg.rows.forEach(mark)`
        } else if (callees.length === 0 && libraryCall(node).name === "Object.assign" && libraryCall(node).args.length > 0) {
          changed.read.push({ e: libraryCall(node).args[0], node, part: [], anew: false, own: true, making: constructing }); // `Object.assign(cfg.page, more)`
        }
        for (const unit of callees) {
          node.arguments?.forEach((argument, i) => {
            if (!unit.fn.params[i]?.mutated) return;
            given.push({ unit, who: i, e: argument, node, making: constructing });
            changed.types.add(typeOf(argument));
          });
        }
      }
      ts.forEachChild(node, (child) => visit(child, constructing, owner));
    };
    for (const { body, owner } of code) {
      const constructing = owner !== undefined && (ts.isConstructorDeclaration(owner) || ts.isClassDeclaration(owner));
      seen = false;
      for (const node of body) visit(node, constructing, owner);
      if (!seen && units.get(owner)?.facts.thisMutated) changed.whole.add(classOf(owner));
    }
    const parts = partsChanged(changed.read, given);
    for (const { unit, who, e, node, making } of given) changedAt(e, node, making, parts(unit, who));
    return changed;
  }

  /** The function of the program that `S.prototype.add.call(s, 1)`, `.apply`
   * and `.bind` run, `on` what and with which `args`; `isKept`: later, or
   * never. */
  function lentBy(call) {
    const by = memberAt(call.expression).text;
    if (!["call", "apply", "bind"].includes(by) || !inLibrary(call) || call.arguments.length === 0) return undefined;
    const unit = units.get(signatureOf(checker.getTypeAtLocation(call.expression.expression))?.declaration);
    if (unit === undefined) return undefined;
    const [on, ...args] = call.arguments;
    const list = by === "apply" && args.length > 0 ? bare(args[0]) : undefined;
    const runs = ts.isCallExpression(call.parent) && (call.parent.expression === call || (CALLS_ONLY.has(methodOf(call.parent)) && inLibrary(call.parent)));
    return { unit, on, args: by !== "apply" ? args : list && ts.isArrayLiteralExpression(list) ? [...list.elements] : [], isKept: by === "bind" && !runs };
  }
  const SETS_A_MEMBER = new Set(["Reflect.set", "Reflect.deleteProperty", "Reflect.defineProperty", "Object.defineProperty"]);

  /** Which parts of what they are given the functions of the program change:
   * gives the changes by a unit and the place of its parameter, or `this`,
   * and all of it where nothing shows them. `read` is what the code changes
   * itself (`changes`), `given` what it gives to a unit that changes it. A
   * function that calls itself changes what it is seen to change by then. */
  function partsChanged(read, given) {
    // Places are the `this` and the parameters of the units, and variables.
    const spots = new Map();
    const spot = (unit, who) => {
      if (!spots.has(unit)) spots.set(unit, new Map());
      if (!spots.get(unit).has(who)) spots.get(unit).set(who, { unit, who });
      return spots.get(unit).get(who);
    };
    const takers = new Map();
    const take = (unit, who, taker) => push(takers, spot(unit, who), taker);
    // The parameter, or the `this`, that a value is a part of.
    const spotOf = ({ origin, path }) => {
      if (origin === undefined) return [];
      if (origin.kind === ts.SyntaxKind.ThisKeyword || origin.kind === ts.SyntaxKind.SuperKeyword) {
        const on = [];
        for (let node = origin.parent; node !== undefined && !ts.isClassLike(node); node = node.parent) {
          if (!ts.isFunctionLike(node)) continue;
          const unit = units.get(node) ?? literals.get(node);
          if (unit !== undefined) on.push({ place: spot(unit, "this"), path });
          if (!ts.isArrowFunction(node)) break;
        }
        return on;
      }
      const { decl, steps } = declared(origin);
      const unit = decl !== undefined && ts.isParameter(decl) ? units.get(decl.parent) ?? literals.get(decl.parent) : undefined;
      if (unit === undefined) return [];
      return [{ place: spot(unit, decl.parent.parameters.indexOf(decl)), path: decl.dotDotDotToken ? undefined : [...steps, ...path] }];
    };
    const placeOf = ({ origin, member, path, fresh }) => (member !== undefined ? []
      : isNode(origin) ? spotOf({ origin, path }).map((taker) => ({ ...taker, fresh })) : [{ place: origin, path, fresh }]);
    const isSpot = (place) => place.who !== undefined;
    const parts = new Changes(
      (place) => (isSpot(place) ? takers.get(place) ?? [] : [...spotOf(rootOfName(place)), ...takesFrom(place).flatMap(placeOf)]),
      (place) => (isSpot(place) ? PARTS_FOLLOWED : PARTS_OF_A_NAME),
    );
    for (const { e, part, anew, own } of read) {
      for (const taker of comesFrom(e).flatMap(placeOf)) parts.add(taker.place, carried(taker, { path: part, anew, own }));
    }
    for (const { unit, who, e } of given) for (const taker of comesFrom(e).flatMap(placeOf)) take(unit, who, taker);
    // A function type, a method an interface asks for and one that classes
    // write anew do what the functions behind them do.
    const alike = (unit, source) => {
      take(source, "this", { place: spot(unit, "this"), path: [] });
      unit.fn.params.forEach((_, i) => {
        const last = source.fn.params.length - 1;
        if (i <= last || source.fn.params[last]?.rest) take(source, Math.min(i, last), { place: spot(unit, i), path: [] });
      });
    };
    for (const kind of kinds.values()) for (const source of kind.sources) alike(kind, source);
    for (const [unit, methods] of behind) for (const method of methods) alike(unit, method);
    for (const [decl, unit] of units) {
      const over = ts.isMethodDeclaration(decl) && ts.isClassDeclaration(decl.parent) ? overridden(decl) : undefined;
      if (over !== undefined) alike(over, unit);
    }
    // An accessor that changes its object is called where a member is read.
    const byAccessor = (callees) => [...callees ?? []].some((decl) => ts.isAccessor(decl) && units.get(decl)?.method?.mutates_this);
    for (const unit of [...units.values(), ...literals.values()]) {
      if (byAccessor(unit.facts?.thisCallees)) parts.add(spot(unit, "this"), ALL_OF_IT);
      unit.fn.params.forEach((param, who) => {
        if (byAccessor(unit.facts?.paramCallees.get(param.name))) parts.add(spot(unit, who), ALL_OF_IT);
      });
    }
    parts.spread();
    // What is known to change, though no change is seen, may be any part.
    for (const unit of [...units.values(), ...literals.values(), ...kinds.values()]) {
      const flagged = [...(unit.method?.mutates_this ? ["this"] : []), ...unit.fn.params.flatMap((param, who) => (param.mutated ? [who] : []))];
      for (const who of flagged) if (!parts.found.has(spot(unit, who))) parts.add(spot(unit, who), ALL_OF_IT);
    }
    parts.spread();
    return (unit, who) => parts.found.get(spot(unit, who)) ?? [ALL_OF_IT];
  }

  /** The units a call may run: of a method, one for each type of a union, of
   * a function in a function that is called by its name, that one alone. */
  function unitsOf(call) {
    if (!ts.isCallExpression(call) && !ts.isNewExpression(call)) return [];
    const decl = resolvedDeclaration(call);
    const found = new Set([decl === undefined ? literals.get(literalCalled(call)) ?? called(call) : units.get(decl)]);
    const name = memberAt(call.expression)?.text;
    const on = name !== undefined ? checker.getTypeAtLocation(call.expression.expression) : undefined;
    for (const type of on?.isUnion() ? on.types : []) {
      for (const each of checker.getPropertyOfType(type, name)?.declarations ?? []) found.add(units.get(each));
    }
    found.delete(undefined);
    return [...found];
  }

  /** The unit of the nearest method above that a method is written over. */
  const parents = new Map();
  function overridden(method) {
    if (ts.isComputedPropertyName(method.name)) return undefined;
    for (let cls = method.parent, i = 0; cls !== undefined && i < 64; i++) {
      if (!parents.has(cls)) parents.set(cls, parentClass(cls));
      cls = parents.get(cls);
      const over = cls?.members.find((m) => ts.isMethodDeclaration(m) && units.has(m) && m.name.getText() === method.name.getText());
      if (over !== undefined) return units.get(over);
    }
    return undefined;
  }

  const push = (map, key, value) => {
    if (!map.has(key)) map.set(key, []);
    map.get(key).push(value);
  };
  /** Whether the function an argument names (`mark`, `this.mark`) changes
   * something it is given. */
  function changesWhatItGets(argument) {
    const name = ts.isPropertyAccessExpression(argument) ? argument.name : argument;
    if (!ts.isIdentifier(name)) return false;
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
      withCode = { all: new Set(), accessors: new Set(), makers: [] };
      const visit = (node) => {
        const maker = makerOf(node);
        if (maker !== undefined) withCode.makers.push(maker);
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

  const isCode = (d) => ts.isAccessor(d) || ts.isMethodDeclaration(d);
  /** The type of the objects that a class or a literal with code makes. */
  function makerOf(node) {
    if (ts.isClassExpression(node)) return checker.getTypeAtLocation(node).getConstructSignatures()[0]?.getReturnType();
    const makes = ts.isClassDeclaration(node)
      || (ts.isObjectLiteralExpression(node) && node.properties.some((p) => isCode(p) || ts.isSpreadAssignment(p)));
    return makes ? checker.getTypeAtLocation(node) : undefined;
  }

  const runs = new Map();
  /** Whether a member named like one of `whole` may be code of an object of
   * `type`: the object may be of any class, or literal, with such code that
   * has every member the type asks for. */
  function mayRun(type, name, whole) {
    if (!whole.has(name)) return false;
    const key = `${whole === accessors()} ${name}`;
    if (!runs.has(type)) runs.set(type, new Map());
    const known = runs.get(type);
    if (!known.has(key)) {
      const written = whole === accessors() ? ts.isAccessor : isCode;
      const has = (each) => checker.getPropertyOfType(each, name)?.declarations?.some(written) === true;
      known.set(key, (type.isUnion() ? type.types : [type]).some((each) => {
        if (each.flags & (ts.TypeFlags.Undefined | ts.TypeFlags.Null)) return false;
        if (!(each.flags & (ts.TypeFlags.Object | ts.TypeFlags.Intersection)) || has(each)) return true;
        const asked = checker.getPropertiesOfType(each).filter((p) => !(p.flags & ts.SymbolFlags.Optional));
        return methodNames().makers.some((maker) => has(maker) && asked.every((p) => checker.getPropertyOfType(maker, p.name) !== undefined));
      }));
    }
    return known.get(key);
  }

  /** The name of the member an expression reads: `rows` in `cfg.rows` and
   * `cfg["rows"]`; undefined for an element. */
  const memberAt = (e) => (ts.isPropertyAccessExpression(e) ? e.name
    : ts.isElementAccessExpression(e) && ts.isStringLiteralLike(e.argumentExpression) ? e.argumentExpression : undefined);
  /** Whether an expression is a place in a list or a table (`rows[0]`,
   * `table[key]`): another value there leaves the one that was there alone. */
  function isSlot(e) {
    const type = checker.getTypeAtLocation(e.expression);
    if (checker.isArrayType(type) || checker.isTupleType(type)) return memberAt(e) === undefined;
    return checker.getIndexInfosOfType(type).length > 0 && checker.getPropertiesOfType(type).length === 0;
  }
  /** What a member or an element adds to a path: the member's name, or `*`,
   * any part: an element, or a member that may be code named in `whole`,
   * which may use all of the object. */
  function stepOf(e, whole = methodNames().all) {
    const name = memberAt(e)?.text;
    return name === undefined || mayRun(checker.getTypeAtLocation(e.expression), name, whole) ? "*" : name;
  }
  /** The same for a name in a pattern (`{ rows }`, `{ rows: own }`). */
  function stepInto(part, whole = methodNames().all) {
    const from = part.propertyName ?? part.name;
    const named = ts.isObjectBindingPattern(part.parent) && !part.dotDotDotToken && (ts.isIdentifier(from) || ts.isStringLiteral(from));
    return named && !mayRun(checker.getTypeAtLocation(part.parent), from.text, whole) ? from.text : "*";
  }

  /** The members an expression is a part of or goes through (`items` and
   * `store` for `this.store.items`), also by way of variables, each with the
   * path from there to the expression, `fresh` where that is a new list or
   * object (`carried`). */
  function membersOf(e) {
    const out = [];
    let path = [];
    let fresh = false;
    let alone = true;
    const any = (next) => {
      path = ["*", ...path];
      return next;
    };
    for (let i = 0; i < 64; i++) {
      e = bare(e);
      fresh ||= alone && path.length === 0 && isMade(e);
      if (memberAt(e) !== undefined) {
        out.push({ member: checker.getSymbolAtLocation(memberAt(e)), path, fresh });
        path = [stepOf(e), ...path];
        e = e.expression;
      } else if (ts.isElementAccessExpression(e)) e = any(e.expression);
      else if (ts.isBinaryExpression(e)) e = e.left;
      else if (givesItself(e)) e = e.expression.expression;
      else if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) {
        e = any(ts.isIdentifier(e.expression.expression) && ["Object", "Array"].includes(e.expression.expression.text) && e.arguments.length > 0
          ? e.arguments[0] : e.expression.expression);
      } else if (ts.isArrayLiteralExpression(e) && e.elements.length === 1 && ts.isSpreadElement(e.elements[0])) e = any(e.elements[0].expression);
      else if (ts.isIdentifier(e)) {
        const symbol = targetSymbol(symbolOf(e));
        let decl = symbol?.valueDeclaration;
        alone &&= path.length > 0 || symbol === undefined || !isStored(symbol);
        while (decl !== undefined && ts.isBindingElement(decl)) {
          fresh ||= alone && path.length === 0 && isRest(decl);
          const from = decl.propertyName ?? decl.name;
          if (ts.isObjectBindingPattern(decl.parent) && ts.isIdentifier(from)) {
            out.push({ member: checker.getPropertyOfType(checker.getTypeAtLocation(decl.parent), from.text), path, fresh });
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

  /** Whether a change of a member (`changes`) can be seen in the value at
   * the path `held` of it by who uses `uses` from there. */
  const memberChanges = (member, held, uses) => changes().assigned.has(member)
    || changesOf(member).some((change) => touches(change, held, uses));

  /** The changes inside a member, also by way of a variable that is assigned
   * later (`let row; row = this.rows[0]`) and by a library function
   * (`Object.assign(this.store, more)`). */
  let anyhow;
  function changesOf(member) {
    if (anyhow === undefined) {
      anyhow = new Map();
      const isName = ({ origin }) => origin !== undefined && !isNode(origin);
      const names = new Changes((name) => takesFrom(name).filter(isName).map(({ origin, ...from }) => ({ place: origin, ...from })), () => PARTS_OF_A_NAME);
      const tell = (member, change) => { if (change !== undefined) push(anyhow, member, change); };
      for (const { e, part, anew, own, making } of changes().read) {
        if (making && rootOf(e).origin?.kind === ts.SyntaxKind.ThisKeyword) continue;
        for (const from of comesFrom(e)) {
          const change = carried(from, { path: part, anew, own });
          if (isName(from)) names.add(from.origin, change);
          else if (from.member !== undefined) tell(from.member, change);
        }
      }
      names.spread();
      for (const [name, found] of names.found) {
        for (const { member: at, ...from } of takesFrom(name)) {
          if (at !== undefined) for (const change of found) tell(at, carried(from, change));
        }
      }
    }
    return [...changes().inside.get(member) ?? [], ...anyhow.get(member) ?? []];
  }

  /** Whether objects of a class change after they are made. */
  const objectsChange = (cls) => cls.members.some((m) => units.get(m)?.method?.mutates_this === true
    || (ts.isPropertyDeclaration(m) && changes().members.has(checker.getSymbolAtLocation(m.name))));

  /** What an expression is, or is a part of, `origin`: a variable (`store`
   * for `store.items`, also through `const { items } = store`), by its
   * symbol, else the expression it starts with (`this`). `path` is the way
   * from there. */
  function rootOf(e, passed = 0) {
    let path = [];
    e = bare(e);
    while (ts.isPropertyAccessExpression(e) || ts.isElementAccessExpression(e)) {
      path = [stepOf(e), ...path];
      e = bare(e.expression);
    }
    if (!ts.isIdentifier(e)) return { origin: e, path };
    const root = rootOfName(targetSymbol(symbolOf(e)), passed);
    return { origin: root.origin, path: [...root.path, ...path] };
  }
  /** The same for a variable: what it is bound to where that is a part of
   * another, `passed` how many were on the way. */
  function rootOfName(symbol, passed = 0) {
    const { decl, steps } = declared(symbol);
    const from = decl !== undefined && ts.isVariableDeclaration(decl) && decl.initializer && bare(decl.initializer);
    const part = from && (ts.isIdentifier(from) || ts.isPropertyAccessExpression(from) || ts.isElementAccessExpression(from)
      || from.kind === ts.SyntaxKind.ThisKeyword);
    if (!part || passed === 16) return { origin: symbol, path: [] };
    const root = rootOf(from, passed + 1);
    return { origin: root.origin, path: [...root.path, ...steps] };
  }

  /** The same through the variables that hold one of what is in a list or a
   * map: `row` of `for (const row of this.rows)`, `this.rows.find(..)`,
   * `[row] = this.rows` and `this.rows.forEach((row) => ..)`. `by`: the
   * variables on the way. */
  function sourceOf(e) {
    let { origin, path } = rootOf(e);
    let known = { origin, path, by: new Set() };
    const by = [];
    for (let i = 0; i < 16 && origin !== undefined; i++) {
      const from = isNode(origin) ? listOf(origin, path) : boundTo(origin);
      if (from === undefined) break;
      if (!isNode(origin)) by.push(origin);
      const root = rootOf(from.e);
      origin = root.origin;
      path = cut([...root.path, ...from.path ?? [...from.steps, ...path]]);
      if (!isNode(origin) || origin.kind === ts.SyntaxKind.ThisKeyword) known = { origin, path, by: new Set(by) };
    }
    return known;
  }
  /** What a variable is bound to that is no part of another by its name:
   * `{ e, steps }`, `steps` the way from the value of `e`. */
  function boundTo(symbol) {
    const { decl, steps } = declared(symbol);
    if (decl === undefined || isOfModule(symbol)) return undefined;
    if (ts.isParameter(decl)) {
      const call = decl.parent.parent;
      const isEach = isLiteral(decl.parent) && ts.isCallExpression(call) && ts.isPropertyAccessExpression(call.expression) && CALLS_ONLY.has(methodOf(call)) && inLibrary(call)
        && decl.parent.parameters.indexOf(decl) === (methodOf(call).startsWith("reduce") ? 1 : 0);
      return isEach && methodOf(call) !== "from" ? { e: call.expression.expression, steps: ["*", ...steps] } : undefined;
    }
    if (!ts.isVariableDeclaration(decl)) return undefined;
    if (ts.isForOfStatement(decl.parent.parent)) return { e: decl.parent.parent.expression, steps: ["*", ...steps] };
    if (decl.initializer) return { e: decl.initializer, steps };
    const later = assignedLater().get(symbol) ?? [];
    return later.length === 1 ? later[0] : undefined;
  }
  /** Those that give one of what is in their object, and those that give a
   * list of the same. */
  const ONE_OF = new Set(["find", "findLast", "at", "get"]);
  const ALL_OF = new Set(["filter", "slice", "toSorted", "toReversed", "values", "sort", "reverse"]);
  /** What a value at `path` of the call or the list `e` is a part of:
   * `{ e, path }`. */
  function listOf(e, path) {
    e = bare(e);
    if (ts.isBinaryExpression(e) && [ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.BarBarToken].includes(e.operatorToken.kind)) return { e: e.left, path };
    if (ts.isArrayLiteralExpression(e) && e.elements.length === 1 && ts.isSpreadElement(e.elements[0]) && path.length > 0) return { e: e.elements[0].expression, path };
    if (!ts.isCallExpression(e) || !ts.isPropertyAccessExpression(e.expression) || !inLibrary(e)) return undefined;
    const name = methodOf(e);
    const { name: known, args } = libraryCall(e);
    const of = known === "Object.values" || known === "Object.entries" ? args[0] : e.expression.expression;
    if (of === undefined || (known !== undefined && of !== args[0])) return undefined;
    if (ONE_OF.has(name)) return { e: of, path: ["*", ...path] };
    if (name === "entries") return path.length > 1 ? { e: of, path: path.slice(1) } : undefined;
    return ALL_OF.has(name) && (path.length > 0 || SAME.has(name)) ? { e: of, path } : undefined;
  }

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

  /** The same where an object of an interface may be of a class with an
   * accessor of a name. */
  const anyCode = (uses) => uses.map((step) => (methodNames().all.has(step) ? "*" : step));

  /** The functions that are no unit and that others take or keep: what their
   * parameters are is not for the code around them to say, as it is for a
   * function that is only called by its name there. */
  let given;

  /** The parameter `origin` is, or is taken apart from: `{ unit, index, name }`.
   * One of the unit `owner` declares, which `node` is in, or of a function
   * around `node` that is `given`. */
  function parameterOf(origin, node, owner) {
    let decl = origin?.valueDeclaration;
    while (decl !== undefined && (ts.isBindingElement(decl) || ts.isObjectBindingPattern(decl) || ts.isArrayBindingPattern(decl))) decl = decl.parent;
    if (decl === undefined || !ts.isParameter(decl)) return undefined;
    const fn = decl.parent;
    const isAround = given.has(fn) && ts.findAncestor(node.parent, (at) => at === fn) !== undefined;
    const unit = fn === owner ? units.get(fn) : isAround ? literals.get(fn) : undefined;
    if (unit === undefined) return undefined;
    const index = fn.parameters.indexOf(decl);
    return { unit, index, name: fn === owner ? unit.fn.params[index]?.name : excerptOf(decl.name) };
  }

  /** A function that stays after `owner` has returned holds what it uses. In
   * Rust that is a copy: of a parameter `owner` borrowed, of the object a
   * method runs on. Where `owner` changes the parameter later, or the class
   * changes what is used, the copy would not show it, so the conversion stops.
   * An object by its interface (`isObject`, issue #157) is the same one there,
   * no copy. A copy of a parameter whose type the program changes elsewhere is
   * noted; `checkGiven` looks at what calls give the parameter. */
  function checkKept(node, owner) {
    const cls = owner && ts.findAncestor(owner, ts.isClassDeclaration);
    const copies = new Set();
    let refused;
    const visit = (at, own) => {
      if (at.kind === ts.SyntaxKind.ThisKeyword && own) {
        const p = at.parent;
        const field = ts.isPropertyAccessExpression(p) ? checker.getSymbolAtLocation(p.name) : undefined;
        const type = field && checker.getTypeAtLocation(p);
        // A member is read for itself, a method is called on the object.
        const alone = type && functionNamed(p.name) === undefined && !(field.flags & (ts.SymbolFlags.Method | ts.SymbolFlags.Accessor));
        const { assigned, whole } = changes();
        const changing = alone
          ? (isObject(type) ? assigned.has(field) : usesOf(p).some((use) => memberChanges(field, [], anyCode(usesIn(type, use)))))
            || (!unchangeable(type) && whole.has(cls))
          : objectsChange(cls);
        if (changing) refused ??= "it uses `this`, which changes";
      } else if (ts.isIdentifier(at) && isRead(at) && sourceAt(at, node).origin?.kind === ts.SyntaxKind.ThisKeyword) {
        if (partOfThisChanges(at, cls, sourceAt(at, node))) refused ??= "it uses `this`, which changes";
      } else if (ts.isIdentifier(at) && isRead(at)) {
        const type = checker.getTypeAtLocation(at);
        const { origin, path, by } = sourceAt(at, node);
        const { unit, index, name } = parameterOf(origin, node, owner) ?? {};
        const param = unit?.fn.params[index];
        if (param === undefined && origin !== undefined && isOfModule(origin) && !isOfModule(targetSymbol(symbolOf(at))) && !isAsItWas(type)) {
          const uses = usesOf(at).map((use) => usesIn(type, use));
          if (uses.some((use) => changesAfter(origin, node, false, path, anyCode(use), by))) refused ??= `it uses a part of ${excerptOf(origin.valueDeclaration.name)}, which changes`;
        } else if (param !== undefined && !isAsItWas(type)) {
          const uses = usesOf(at).map((use) => usesIn(type, use));
          if (uses.some((use) => changesAfter(origin, node, param.mutated, path, anyCode(use), by))) refused ??= `it uses the parameter ${name}, which ${unit.fn.name ?? "its function"} changes`;
          else for (const use of uses) holding.push({ unit, index, uses: cut([...declared(origin).steps, ...path, ...use]) });
          if (changes().types.has(checker.typeToString(type))) copies.add(param.pattern ?? name);
        }
      }
      const lexical = own && !(ts.isFunctionLike(at) && !ts.isArrowFunction(at) && at !== node);
      ts.forEachChild(at, (child) => visit(child, lexical));
    };
    visit(node, (ts.isArrowFunction(node) || ts.isCallExpression(node)) && cls !== undefined);
    if (refused !== undefined) markUnsupported(node, `${CALLBACK_OUTSIDE_V1} (${refused})`);
    else for (const name of copies) note(node, name);
  }

  /** Whether a name for a value of the type holds what it did, whatever
   * changes: a string, a function, or the same object there (`isObject`). */
  const isAsItWas = (type) => unchangeable(type) || signatureOf(type) !== undefined || isObject(type);

  /** `sourceOf` the name `at` in the kept function `node`, one of its own by
   * what the code there binds it to alone. */
  const sourceAt = (at, node) => {
    const { decl } = declared(targetSymbol(symbolOf(at)));
    return decl !== undefined && ts.findAncestor(decl, (outer) => outer === node) === undefined ? sourceOf(at) : { ...rootOf(at), by: new Set() };
  };
  /** Whether a variable is one of a module, not of a function or a loop. */
  function isOfModule(symbol) {
    const decl = isNode(symbol) ? undefined : declared(symbol).decl;
    return decl !== undefined && ts.isVariableDeclaration(decl) && inProject(decl) && ts.isVariableStatement(decl.parent.parent) && ts.isSourceFile(decl.parent.parent.parent);
  }

  /** Whether what a kept function uses by the name `name` of the object of
   * the class `cls` (`const self = this`), or of a part of it (`const rows =
   * this.rows`), its `source`, changes. A field that gets another value leaves
   * the name what it was. */
  function partOfThisChanges(name, cls, { origin, path }) {
    const type = checker.getTypeAtLocation(name);
    if (cls === undefined || isAsItWas(type)) return false;
    return usesOf(name).some((use) => {
      const [step, ...rest] = [...path, ...usesIn(type, use)];
      const field = step === undefined ? undefined : checker.getPropertyOfType(checker.getTypeAtLocation(origin), step);
      if (field === undefined || (field.flags & ts.SymbolFlags.Property) === 0) return objectsChange(cls);
      const held = path.slice(1);
      return (!unchangeable(checker.getTypeOfSymbol(field)) && changes().whole.has(cls))
        || changesOf(field).some((change) => touches(change, held, anyCode(rest.slice(held.length))))
        || (path.length === 0 && changes().assigned.has(field));
    });
  }

  /** The parameters that kept functions hold a copy of, and the path they
   * use of it. */
  const holding = [];

  /** Whether the object of the variable `origin` changes after `node`, a
   * call or a function that takes a copy of what is at the path `held` of it
   * and uses `uses` of that: further down, in a loop around both or in
   * another function. `somewhere` says that it does change, be it at a place
   * not seen. `way`: the variables the copy was taken by (`sourceOf`), which
   * hold another part of it in the next round of a loop. */
  function changesAfter(origin, node, somewhere, held, uses, way = new Set()) {
    const known = changes().places.get(origin) ?? [];
    const late = (change) => change.node !== node && (changes().anyTime.has(change.node) || order.mayFollow(node, change.node, (way.has(change.by) ? change.by : origin)?.valueDeclaration));
    const seen = (places) => places.some((change) => touches(change, held, uses) && late(change));
    const surely = through(origin, true);
    if (seen(known) || seen(surely)) return true;
    if (known.length === 0) return somewhere && (way.size === 0 || surely.length === 0);
    // Where only another part changes: does this one, by another name?
    return known.some(late) && seen(through(origin, false));
  }

  /** The variables (`origin`, a symbol), the `this` (`origin`, its node) and
   * the members (`member`) the value of an expression may come from, each with
   * the path from there, `fresh` where the value is a new list or object
   * (`carried`), and `isSure` where the code shows that it comes from there:
   * what a function of the program gives may be anything it is given. */
  const isNode = (origin) => origin.kind !== undefined;
  function comesFrom(first) {
    const out = [];
    const work = [{ e: first, path: [], fresh: false, isSure: true }];
    for (const { e: written, path, fresh: isNew, isSure } of work) {
      const e = bare(written);
      const fresh = isNew || (path.length === 0 && isMade(e));
      const here = { path, fresh, isSure };
      if (e.kind === ts.SyntaxKind.ThisKeyword || e.kind === ts.SyntaxKind.SuperKeyword) out.push({ origin: e, ...here });
      else if (ts.isPropertyAccessExpression(e)) {
        const member = checker.getSymbolAtLocation(e.name);
        if (member !== undefined) out.push({ member, ...here });
        work.push({ ...here, e: e.expression, path: cut([stepOf(e), ...path]) });
      } else if (ts.isConditionalExpression(e)) work.push({ ...here, e: e.whenTrue }, { ...here, e: e.whenFalse });
      else if (ts.isBinaryExpression(e)) work.push({ ...here, e: e.left }, { ...here, e: e.right });
      else if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) {
        // `rows.sort()` and `Object.assign(cfg, more)`, which is not `more`.
        const itself = givesItself(e) ? e.expression.expression : libraryCall(e).name === "Object.assign" ? libraryCall(e).args[0] : undefined;
        const isGiven = isSure && inLibrary(e) && (GIVES.has(methodOf(e)) || MAKES.has(methodOf(e)));
        for (const each of [e.expression.expression, ...e.arguments]) {
          if (each === itself) work.push({ ...here, e: each });
          else work.push({ e: each, path: cut(["*", ...path]), fresh: fresh || (itself !== undefined && path.length === 0), isSure: isGiven });
        }
      } else if (ts.isIdentifier(e)) {
        const symbol = targetSymbol(symbolOf(e));
        if (symbol !== undefined) out.push({ origin: symbol, ...here });
      } else if (!ts.isFunctionLike(e)) {
        const isHere = isSure && !ts.isCallExpression(e) && (!ts.isNewExpression(e) || isMade(e));
        ts.forEachChild(e, (child) => {
          // `rows[at.n]` is no part of `at`.
          const isKey = ts.isElementAccessExpression(e) && child === e.argumentExpression;
          if (!ts.isTypeNode(child)) work.push({ e: child, path: cut(["*", ...path]), fresh, isSure: isHere && !isKey });
        });
      }
    }
    return out;
  }

  /** What is assigned to each variable after it is declared, also `rows` by
   * `[rows] = lists` and `({ rows } = cfg)`: `{ e, steps }` (`boundTo`). */
  let assignedTo;
  function assignedLater() {
    if (assignedTo !== undefined) return assignedTo;
    assignedTo = new Map();
    const bind = (target, e, steps) => {
      target = bare(target);
      if (ts.isIdentifier(target)) push(assignedTo, targetSymbol(symbolOf(target)), { e, steps });
      else if (ts.isBinaryExpression(target)) bind(target.left, e, steps); // with a default
      else if (ts.isArrayLiteralExpression(target)) target.elements.forEach((part) => bind(ts.isSpreadElement(part) ? part.expression : part, e, [...steps, "*"]));
      else if (ts.isObjectLiteralExpression(target)) {
        for (const part of target.properties) {
          const step = part.name !== undefined && ts.isIdentifier(part.name) && !methodNames().all.has(part.name.text) ? part.name.text : "*";
          bind(ts.isPropertyAssignment(part) ? part.initializer : part.name ?? part.expression, e, [...steps, step]);
        }
      }
    };
    const visit = (node) => {
      if (ts.isBinaryExpression(node) && assignments.has(node.operatorToken.kind)) bind(node.left, node.right, []);
      else if (ts.isForOfStatement(node) && !ts.isVariableDeclarationList(node.initializer)) bind(node.initializer, node.expression, ["*"]);
      ts.forEachChild(node, visit);
    };
    for (const { body } of code) body.forEach(visit);
    return assignedTo;
  }

  /** `comesFrom` of the values a variable is bound to, with the paths from
   * there to what the variable holds. */
  const taken = new Map();
  function takesFrom(symbol) {
    if (!taken.has(symbol)) {
      const bound = [...assignedLater().get(symbol) ?? []];
      const isAlone = !isStored(symbol);
      const { decl, steps } = declared(symbol);
      if (decl !== undefined && ts.isVariableDeclaration(decl)) {
        if (ts.isForOfStatement(decl.parent.parent)) bound.push({ e: decl.parent.parent.expression, steps: ["*"] });
        else if (decl.initializer) bound.push({ e: decl.initializer, steps });
      } else if (decl !== undefined && ts.isParameter(decl) && isLiteral(decl.parent) && ts.isCallExpression(decl.parent.parent)) {
        bound.push(boundTo(symbol) ?? { e: decl.parent.parent, steps: ["*"] }); // `cfg.rows.forEach((row) => ..)`
      }
      taken.set(symbol, bound.flatMap(({ e, steps: more }) => comesFrom(e).map((from) => ({ ...from, path: cut([...from.path, ...more]), fresh: isAlone && ((from.fresh && more.length === 0) || isRest(symbol.valueDeclaration)) }))));
    }
    return taken.get(symbol);
  }

  /** The changes by the variable they are written at, who takes what from a
   * variable, and the variables that are a part of an origin (`rootOf`):
   * those that a changed value may come from, read once. */
  let holders;
  function readHolders() {
    holders = { changes: new Map(), takers: new Map(), starts: new Map() };
    const names = new Set();
    for (const { e, node, part, anew, own } of changes().read) {
      for (const { origin, ...from } of comesFrom(e)) {
        const change = origin && carried(from, { path: part, anew, own });
        if (change === undefined) continue;
        names.add(origin);
        push(holders.changes, origin, { node, ...change, isSure: from.isSure });
      }
    }
    for (const name of names) {
      const { origin, path } = isNode(name) ? { origin: name, path: [] } : rootOfName(name);
      push(holders.starts, origin, { name, path: cut(path) });
      for (const { origin: from, path: way, fresh, isSure } of isNode(name) ? [] : takesFrom(name)) {
        if (from === undefined) continue;
        names.add(from);
        push(holders.takers, from, { name, path: way, fresh, isSure });
      }
    }
  }

  /** `places` by every variable a changed value may come from (`for (const
   * row of cfg.rows) row.n = 1`), read when it is asked for. A variable that
   * is met again by another path holds any part, and is then done. `by`: the
   * variable a change is written at. `surely`: only what `isSure`. */
  const changedThrough = [new Map(), new Map()];
  function through(origin, surely) {
    if (holders === undefined) readHolders();
    const known = changedThrough[surely ? 1 : 0];
    if (!known.has(origin)) {
      const ways = new Map();
      const work = [...(holders.starts.get(origin) ?? [])];
      for (const { name, path, fresh = false } of work) {
        const before = ways.get(name);
        if (before !== undefined && (before.path[0] === "*" || before.path.join() === path.join()) && (fresh || !before.fresh)) continue;
        const way = { path: before === undefined ? path : ["*"], fresh: fresh && before?.fresh !== false };
        ways.set(name, way);
        for (const { name: taker, path: more, fresh: isNew, isSure } of holders.takers.get(name) ?? []) {
          if (isSure || !surely) work.push({ name: taker, path: cut([...way.path, ...more]), fresh: isNew || (way.fresh && more.length === 0) });
        }
      }
      known.set(origin, [...ways].flatMap(([name, way]) => (holders.changes.get(name) ?? [])
        .filter(({ isSure }) => isSure || !surely)
        .map((change) => ({ node: change.node, by: name, ...carried(way, change) })).filter(({ path }) => path !== undefined)));
    }
    return known.get(origin);
  }

  /** The property `name` of a class where it is one: read for itself. */
  function alone(cls, name) {
    const member = cls.members.find((m) => ts.isPropertyDeclaration(m) && m.name.getText() === name);
    return member && checker.getSymbolAtLocation(member.name);
  }

  /** Stops at the call `node`, once: a function that stays uses its
   * `argument`, which changes. */
  const stopped = new Set();
  function stopsAt(node, argument) {
    if (!stopped.has(node)) markUnsupported(node, `${CALLBACK_OUTSIDE_V1} (a function that stays uses ${excerptOf(argument)}, which changes)`);
    stopped.add(node);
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
        const { origin, path: held, by } = sourceOf(argument);
        const used = usesIn(checker.getTypeAtLocation(argument), uses);
        const caller = parameterOf(origin, node, owner);
        const own = origin?.kind === ts.SyntaxKind.ThisKeyword;
        const cls = own ? classOf(origin) : undefined;
        // Without a class, `this` is an object like any other of its type.
        const type = checker.getTypeAtLocation(argument);
        const untyped = own && cls === undefined && (type.flags & ts.TypeFlags.Any) !== 0;
        if (untyped) note(node, excerptOf(argument));
        const stale = cls === undefined
          ? (own ? !untyped && changes().types.has(checker.typeToString(type))
            : changesAfter(origin, node, caller?.unit.fn.params[caller.index]?.mutated === true, held, used, by))
          : bare(argument) === origin ? (alone(cls, used[0]) ? changes().whole.has(cls) || memberChanges(alone(cls, used[0]), [], used.slice(1)) : objectsChange(cls))
            : changes().whole.has(cls) || membersOf(argument).some(({ member, path }) => changesOf(member).some((change) => touches(change, path, used)));
        if (caller !== undefined && !stale) holding.push({ ...caller, uses: cut([...declared(origin).steps, ...held, ...used]) });
        if (stale) stopsAt(node, argument);
      }
    }
  }

  return {
    register, called, named, takes, literals: () => literals.values(), read, takeAlike, spread, finish, stopsAt,
    /** What the program changes, and by which way, for shared_objects.mjs. */
    found: { changes, holding, declared, membersOf, memberAt, stepOf, symbolOf, usesOf, usesIn, touches },
  };
}
