// The objects of a TypeScript program that two places hold (issue #272).
//
// In Rust a field has a value of its own: `private logger =
// Logger.getInstance()`, `this.store = store` and `{ store }` put a copy
// there. That is the same while nothing changes the object, or while only one
// of the places is used after that. Else a change by one name would be missing
// in the other. This finds where an object gets into a field, follows a
// parameter back to what the calls give it, and looks at what runs after that.

import ts from "typescript";

import { bare, isAccess, wrapped } from "./syntax.mjs";

const { SyntaxKind } = ts;
const EITHER = new Set([SyntaxKind.BarBarToken, SyntaxKind.QuestionQuestionToken, SyntaxKind.AmpersandAmpersandToken]);
const SETS = new Set([
  SyntaxKind.EqualsToken, SyntaxKind.QuestionQuestionEqualsToken, SyntaxKind.BarBarEqualsToken, SyntaxKind.AmpersandAmpersandEqualsToken,
]);
/** Methods that give an element of what they are called on. */
const ELEMENT_OF = new Set(["find", "findLast", "at", "get", "values", "entries", "next"]);
/** Methods that call a function with each element, at once. */
const EACH = new Set(["forEach", "map", "flatMap", "filter", "some", "every", "find", "findIndex", "findLast", "findLastIndex"]);
/** How many questions about the order of two places are asked: past these an
 * object is taken to be used later. */
const MAX_STEPS = 200_000;

/** `[{ node, name, field, isRun }]`: where (`node`) an object, in the code
 * `name`, gets into the member `field`, one of them is changed later and the
 * other one is used after that, `isRun` where the program does so. Without
 * `field`: a call that gives it to a function that stays. `found` are the
 * answers of `functionValues` on changes, `topLevelOf(e)` the top-level
 * values an expression is or is a part of, `runs(node)` whether the program
 * runs code, `order` what runs after what in one function. */
export function sharedObjects({ checker, sources, units, constItems, handedOut, topLevelOf, targetSymbol, unchangeable, isObject, runs: isReached, order, found }) {
  const { changes, holding, declared, membersOf, memberAt, stepOf, symbolOf, usesOf, usesIn, touches } = found;
  const { within } = order;
  const typeAt = (node) => checker.getTypeAtLocation(node);
  const reached = new Map();
  const runs = (node) => {
    if (!reached.has(node)) reached.set(node, isReached(node));
    return reached.get(node);
  };

  // ------------------------------------------------- what the code names

  const isHere = (symbol) => sources.includes(symbol.valueDeclaration?.getSourceFile());
  const isMember = (symbol) => (symbol.flags & ts.SymbolFlags.Property) !== 0;
  /** One symbol for each variable and member: the checker has others for a
   * member of a class below or of a generic one. */
  const firsts = [new Map(), new Map()];
  const same = (symbol) => {
    symbol = targetSymbol(symbol);
    const decl = symbol?.valueDeclaration;
    if (decl === undefined) return symbol;
    const known = firsts[isMember(symbol) ? 1 : 0]; // `constructor(private store: Store)` declares two
    if (!known.has(decl)) known.set(decl, symbol);
    return known.get(decl);
  };

  /** Where each variable and member is read, and where it gets another
   * value, by its symbol. */
  const reads = new Map();
  const sets = new Map();
  /** The functions and methods used as a value (`on(this.add)`), and what the
   * methods are called on where only a type says which, by their name. */
  const values = new Set();
  const byType = new Map();
  /** `{ e, field, at }`: the expression `e` gets into the member `field`. */
  const stores = [];
  const push = (map, key, value) => {
    if (key === undefined) return;
    if (!map.has(key)) map.set(key, []);
    map.get(key).push(value);
  };
  /** The functions a member may hold (`get: () => store`), by the member. */
  const functions = new Map();
  const store = (e, field, at) => {
    if (field === undefined) return;
    if (ts.isFunctionLike(bare(e))) push(functions, same(field), bare(e));
    else stores.push({ e, field: same(field), at });
  };
  const read = (node) => {
    if (ts.isTypeNode(node) || ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return;
    const name = ts.isIdentifier(node) && !isDeclared(node) ? node : isAccess(node) ? memberAt(node) : undefined;
    const symbol = name && same(ts.isIdentifier(node) ? symbolOf(node) : checker.getSymbolAtLocation(name));
    if (symbol !== undefined) {
      const e = wrapped(node);
      const isSet = ts.isBinaryExpression(e.parent) && e.parent.left === e && e.parent.operatorToken.kind === SyntaxKind.EqualsToken;
      push(isSet ? sets : reads, symbol, node);
      const isCalled = (ts.isCallExpression(e.parent) || ts.isNewExpression(e.parent)) && e.parent.expression === e;
      if (!isCalled) values.add(symbol);
      else if (isAccess(node) && !units.has(checker.getResolvedSignature(e.parent)?.declaration)) push(byType, symbol.name, checker.getNonNullableType(typeAt(node.expression)));
    }
    if (ts.isBindingElement(node) && ts.isObjectBindingPattern(node.parent)) {
      const key = node.propertyName ?? node.name;
      if (ts.isIdentifier(key)) push(reads, same(checker.getPropertyOfType(typeAt(node.parent), key.text)), node.name);
    }
    if (ts.isPropertyDeclaration(node) && node.initializer && !constItems.has(node)) store(node.initializer, checker.getSymbolAtLocation(node.name), node.initializer);
    if (ts.isParameter(node) && ts.isIdentifier(node.name) && ts.isParameterPropertyDeclaration(node, node.parent)) {
      const field = checker.getSymbolsOfParameterPropertyDeclaration(node, node.name.text).find(isMember);
      store(node.name, field, node);
    }
    if (ts.isBinaryExpression(node) && SETS.has(node.operatorToken.kind)) {
      const target = bare(node.left);
      if (isAccess(target) && memberAt(target)) store(node.right, checker.getSymbolAtLocation(memberAt(target)), node);
    }
    if (ts.isObjectLiteralElement(node) && !ts.isSpreadAssignment(node) && !ts.isAccessor(node)) {
      const e = ts.isPropertyAssignment(node) ? node.initializer : ts.isMethodDeclaration(node) ? node : node.name;
      const own = checker.getSymbolAtLocation(node.name);
      const asked = checker.getContextualType(node.parent);
      const typed = asked && own && checker.getPropertyOfType(checker.getNonNullableType(asked), own.name);
      // `{ value }` for `Object.defineProperty` has a field of the library: all such calls share that one.
      for (const field of new Set([own, typed])) if (field === own || (field && isHere(field))) store(e, field, node);
    }
    ts.forEachChild(node, read);
  };
  /** A name that is declared or a member's, not one that is read. */
  const isDeclared = (id) => {
    const { parent } = id;
    return (parent.name === id && !ts.isShorthandPropertyAssignment(parent)) || parent.propertyName === id;
  };
  sources.forEach(read);

  // ------------------------------------------------------ what runs when

  /** The function `node` is in, the construction of the class for the first
   * value of a field, or the file. */
  const homeOf = (node) => {
    const at = ts.findAncestor(node.parent, (n) => ts.isFunctionLike(n) || ts.isPropertyDeclaration(n) || ts.isSourceFile(n));
    if (!ts.isPropertyDeclaration(at) || constItems.has(at)) return ts.isPropertyDeclaration(at) ? at.getSourceFile() : at;
    return at.parent.members.find((m) => ts.isConstructorDeclaration(m) && m.body) ?? at.parent;
  };
  /** Whether an object of the class of the method `decl` may be what is
   * called where only a type says which method that is. */
  const isCalledByType = (decl, symbol) => {
    const cls = decl.parent;
    const on = ts.isClassLike(cls) && !(ts.getCombinedModifierFlags(decl) & ts.ModifierFlags.Static) ? byType.get(symbol?.name) : undefined;
    if (on === undefined) return false;
    return cls.typeParameters !== undefined || on.some((type) => checker.isTypeAssignableTo(typeAt(cls), type));
  };
  /** Where a function is called, undefined where that is not known. */
  const known = new Map();
  const callsOf = (home) => {
    if (known.has(home)) return known.get(home);
    const call = wrapped(home).parent;
    let calls;
    if (ts.isCallExpression(call) && (call.expression === wrapped(home) || (ts.isPropertyAccessExpression(call.expression) && EACH.has(call.expression.name.text)))) calls = [call];
    else if (units.has(home)) {
      const decl = ts.isVariableDeclaration(home.parent) || ts.isPropertyDeclaration(home.parent) ? home.parent : home;
      const symbol = decl.name && same(checker.getSymbolAtLocation(decl.name));
      const isLoose = !ts.isConstructorDeclaration(home) && !ts.isClassDeclaration(home)
        && (values.has(symbol) || isCalledByType(decl, symbol) || ts.isAccessor(home));
      if (!isLoose) calls = (changes().calls.get(units.get(home)) ?? []).map(({ node }) => node);
    }
    known.set(home, calls);
    return calls;
  };
  /** The functions and files a function runs in. */
  const around = new Map();
  const outsideOf = (home) => {
    if (!around.has(home)) {
      const all = new Set([home]);
      for (const each of all) for (const call of ts.isSourceFile(each) ? [] : callsOf(each) ?? []) all.add(homeOf(call));
      around.set(home, all);
    }
    return around.get(home);
  };
  /** Whether a loop runs `node` more than once for one `made`. */
  const isRepeated = (node, made) => order.comesRound(node, node, made);
  const again = (home, made, deep = 0) => {
    if (ts.isSourceFile(home) || within(made, home)) return false;
    const calls = callsOf(home);
    return calls?.length !== 1 || deep > 32 || isRepeated(calls[0], made) || again(homeOf(calls[0]), made, deep + 1);
  };
  /** Whether some call of the function, or of one that calls it, is not known. */
  const isLoose = (home) => [...outsideOf(home)].some((each) => !ts.isSourceFile(each) && callsOf(each) === undefined);
  /** Whether `made` is a variable or a parameter of the function `home`, and
   * no member. A member of a mapped type is declared nowhere. */
  const isLocal = (made, home) => made !== undefined && (ts.isParameter(made) ? !ts.isParameterPropertyDeclaration(made, made.parent) : !ts.isPropertyDeclaration(made))
    && ts.findAncestor(made.parent, ts.isFunctionLike) === home;
  let steps = 0;
  /** For each `made`, what is known not to run before what. */
  const never = new Map();
  const has = (pairs, a, b) => pairs.get(a)?.has(b) === true;
  const put = (pairs, a, b) => {
    if (!pairs.has(a)) pairs.set(a, new Set());
    pairs.get(a).add(b);
  };
  /** Whether `first` may run before `second`, both on the object of the
   * variable, or the member, that `made` declares: goes up the calls of the
   * two functions until both are in one. */
  const before = (first, second, made) => {
    if (!never.has(made)) never.set(made, new Map());
    const [no, seen, work] = [never.get(made), new Map(), []];
    const ask = (a, b) => {
      if (has(no, a, b) || has(seen, a, b)) return;
      put(seen, a, b);
      work.push([a, b]);
    };
    ask(first, second);
    for (const [a, b] of work) {
      if (++steps > MAX_STEPS) return true;
      const [one, other] = [homeOf(a), homeOf(b)];
      if (one === other) {
        // In `new App().run()` the object is made before the method runs.
        if (order.follows(a, b, made) || again(one, made)) return true;
      } else if (ts.isSourceFile(one) && ts.isSourceFile(other)) {
        if (other !== made?.getSourceFile()) return true;
      } else {
        const up = outsideOf(one).has(other) || ts.isSourceFile(other);
        if (!up && isLocal(made, other)) { // another call of `other` has a variable of its own
          if (isLoose(one)) return true;
          continue;
        }
        const calls = callsOf(up ? one : other);
        if (calls === undefined) return true;
        for (const call of calls) if (up) ask(call, b); else ask(a, call);
      }
    }
    for (const [a, b] of work) put(no, a, b);
    return false;
  };

  // ------------------------------------------------- the places of one object

  /** The places the object of `e` is in, the nearest name first: `{ place,
   * path }`, the symbol of a variable, a top-level value or a member of
   * `this`, and the way from there. An object that no name tells is known by
   * the member it is read from. */
  const THIS = {};
  /** The part at `path` of what is at `p`. */
  const further = (p, path) => ({ ...p, path: [...p.path, ...path], isList: p.isList && path.length === 0 });
  const placesOf = (e) => placesAt(e, 0).filter(({ place }) => place !== THIS);
  const placesAt = (e, depth) => {
    e = bare(e);
    if (depth > 16) return [];
    const inside = (from, path = ["*"]) => placesAt(from, depth + 1).map((p) => further(p, path));
    if (e.kind === SyntaxKind.ThisKeyword) return [{ place: THIS, path: [] }];
    if (ts.isConditionalExpression(e)) return [...placesAt(e.whenTrue, depth + 1), ...placesAt(e.whenFalse, depth + 1)];
    if (ts.isBinaryExpression(e)) return EITHER.has(e.operatorToken.kind) ? [...placesAt(e.left, depth + 1), ...placesAt(e.right, depth + 1)] : [];
    if (isAccess(e)) {
      const field = memberAt(e) && same(checker.getSymbolAtLocation(memberAt(e)));
      if (constItems.has(field?.valueDeclaration)) return [{ place: field, path: [] }];
      if (field === undefined) return inside(e.expression);
      // A member the library names. `next().value` is the element itself.
      if (!isHere(field)) return inside(e.expression, field.name === "value" ? [] : [stepOf(e)]);
      if (field.flags & (ts.SymbolFlags.Accessor | ts.SymbolFlags.Method)) return [];
      const all = placesAt(e.expression, depth + 1).map((p) => (p.place === THIS ? { place: field, path: [] } : further(p, [stepOf(e)])));
      return all.length > 0 ? all : [{ place: field, path: [] }];
    }
    if (ts.isCallExpression(e)) {
      const copied = copiesOf(e, depth);
      if (copied.length > 0) return copied;
      const given = topLevelOf(e).filter((p) => !p.copy && !p.taken).map((p) => ({ place: symbolFor(p.root), path: p.key === undefined ? [] : ["*"] }));
      const callee = bare(e.expression);
      const isPart = isAccess(callee) && !units.has(checker.getResolvedSignature(e)?.declaration)
        && (ts.isPropertyAccessExpression(callee) ? ELEMENT_OF.has(callee.name.text) : callee.argumentExpression.getText() === "Symbol.iterator");
      return isPart && given.length === 0 ? inside(callee.expression) : given;
    }
    if (!ts.isIdentifier(e)) return [];
    const symbol = same(symbolOf(e));
    if (symbol === undefined) return [];
    if (!ofNames.has(symbol)) {
      ofNames.set(symbol, []); // `let at = at.next` names itself
      ofNames.set(symbol, placesOfName(symbol, depth));
    }
    return ofNames.get(symbol);
  };
  /** Those of a variable, followed once. */
  const ofNames = new Map();
  const placesOfName = (symbol, depth) => {
    const inside = (from, path) => placesAt(from, depth + 1).map((p) => further(p, path));
    const { decl, steps: way } = declared(symbol);
    const own = [{ place: symbol, path: [] }];
    if (decl !== undefined && ts.isVariableDeclaration(decl)) {
      if (ts.isForOfStatement(decl.parent.parent)) return [...own, ...inside(decl.parent.parent.expression, ["*", ...way])];
      return decl.initializer && !constItems.has(decl) ? [...own, ...inside(decl.initializer, way)] : own;
    }
    const call = decl !== undefined && ts.isParameter(decl) ? wrapped(decl.parent).parent : undefined;
    if (call !== undefined && ts.isCallExpression(call) && ts.isPropertyAccessExpression(call.expression) && EACH.has(call.expression.name.text)) {
      return [...own, ...inside(call.expression.expression, ["*", ...way])];
    }
    return own;
  };
  /** The values a function gives. */
  const resultsOf = (fn) => {
    if (fn.body === undefined || !ts.isBlock(fn.body)) return fn.body ? [fn.body] : [];
    const found = [];
    const visit = (node) => {
      if (ts.isFunctionLike(node)) return;
      if (ts.isReturnStatement(node) && node.expression) found.push(node.expression);
      ts.forEachChild(node, visit);
    };
    visit(fn.body);
    return found;
  };
  /** The places of what `call` gives a copy of where no hint of issue #156
   * says so: from a function in a member (`api.get()`), and in a new array
   * (`return [store]`, `isList`). A parameter is what the call gives it. */
  const copiesOf = (call, depth) => {
    const decl = checker.getResolvedSignature(call)?.declaration;
    const name = memberAt(bare(call.expression));
    const held = units.has(decl) || !name ? [] : functions.get(same(checker.getSymbolAtLocation(name))) ?? [];
    const given = (fn, e) => placesAt(e, depth + 1).flatMap((p) => {
      const argument = fn.parameters.includes(p.place.valueDeclaration) ? call.arguments?.[fn.parameters.indexOf(p.place.valueDeclaration)] : e;
      return argument === e ? [p] : argument === undefined ? [] : placesAt(argument, depth + 1).map((from) => further(from, p.path));
    });
    const whole = held.flatMap((fn) => resultsOf(fn).flatMap((e) => given(fn, e)));
    const listed = (units.has(decl) ? [decl] : held).flatMap((fn) => resultsOf(fn).map(bare).filter(ts.isArrayLiteralExpression)
      .flatMap((list) => list.elements).flatMap((e) => given(fn, e))).map((p) => ({ ...p, isList: true }));
    return [...whole, ...listed].filter(({ place }) => place !== THIS).map((p) => ({ ...p, path: ["*", ...p.path], copy: call }));
  };
  const symbolFor = (decl) => same(checker.getSymbolAtLocation(decl.name));

  /** Every read of a place; what a function gives of it is read where the
   * function is called (`Logger.getInstance()`). */
  const usedAt = new Map();
  const usesAt = (place) => {
    if (usedAt.has(place)) return usedAt.get(place);
    const uses = [];
    for (const node of reads.get(place) ?? []) {
      const home = homeOf(node);
      const calls = handedOut.get(home)?.values.has(place.valueDeclaration) ? callsOf(home) : undefined;
      if (calls === undefined) uses.push({ node, path: undefined });
      else for (const call of calls) uses.push({ node: call, path: undefined });
    }
    const all = uses.flatMap(({ node }) => usesOf(node).map((use) => ({ node, path: usesIn(typeAt(node), use) })));
    usedAt.set(place, all);
    return all;
  };
  /** Every change of the object at a place, by whatever name. */
  let changed;
  /** Those of what a call gave a copy of. */
  const ofCopies = new Map();
  const readChanges = () => {
    if (changed === undefined) {
      changed = new Map();
      for (const { e, node, part, anew } of changes().read) {
        const [places, members] = [placesOf(e), membersOf(e)];
        const by = new Set([...places.map((p) => p.place), ...members.map(({ member }) => same(member))]);
        const add = (at, path) => push(changed, at, { node, path: [...path, ...part], anew, by });
        for (const { member, path } of members) add(same(member), path);
        for (const { place: at, path, copy, isList } of places) {
          if (isList && part.length === 0) continue; // the new array changes, not what is in it
          if (copy !== undefined) push(ofCopies, at, { node, path: [...path, ...part], anew, by, call: copy });
          else if (!isField(at)) add(at, path);
        }
      }
    }
    return changed;
  };
  const changesAt = (place) => readChanges().get(place) ?? [];
  const isField = (symbol) => isMember(symbol) && !constItems.has(symbol.valueDeclaration);

  /** Whether `change` is one of the object that `one` got as a part of
   * `place`: not where both have a nearer name for it, which tells which part
   * it is (`for (const row of rows) { row.n = 1; views.push(new View(row)); }`). */
  const isOf = (change, one, place) => one.names.find((name) => change.by.has(name)) === place;

  /** Whether the object of `one` changes there and is then used at `other`,
   * two of the places that hold it: `place`, the `path` of the object in
   * what they hold in common, and where (`at`) it got into a field, `names`
   * being the places it was in there. `counts` says which code does. */
  const isLost = (one, other, made, counts) => {
    const changes = changesAt(one.place);
    if (changes.length === 0) return false;
    const used = usesAt(other.place).filter(({ node }) => counts(node) && (other.at !== undefined || one.at === undefined || !within(node, one.at)));
    return changes.some((change) => {
      const whole = { ...change, path: [...one.path, ...change.path] };
      const seen = used.filter((use) => touches(whole, other.path, use.path));
      return seen.length > 0 && counts(change.node) && (one.at !== undefined || isOf(change, other, one.place))
        && (other.at === undefined || before(other.at, change.node, made))
        && seen.some((use) => (one.at === undefined || before(one.at, use.node, made)) && before(change.node, use.node, made));
    });
  };

  /** Whether `place` gets another object right after its own went into a
   * field: `const node = new Node(value, this.head); this.head = node;`. */
  const isMoved = (place, at) => (sets.get(place) ?? []).some((node) => {
    const block = ts.findAncestor(node, ts.isStatement).parent;
    return node.pos >= at.end && homeOf(node) === homeOf(at) && within(at, block);
  });

  /** Whether the object literal `node` is, or is in, what its function gives
   * or what a function of the program is given. */
  const isHandedOn = (node) => {
    if (!ts.isObjectLiteralExpression(node)) return false;
    const { parent } = wrapped(node);
    if (ts.isPropertyAssignment(parent)) return isHandedOn(parent.parent);
    if (ts.isCallExpression(parent) || ts.isNewExpression(parent)) return sources.includes(checker.getResolvedSignature(parent)?.declaration?.getSourceFile());
    if (ts.isVariableDeclaration(parent)) return (reads.get(same(checker.getSymbolAtLocation(parent.name))) ?? []).some((name) => ts.isReturnStatement(name.parent));
    return ts.isReturnStatement(parent) || (ts.isArrowFunction(parent) && wrapped(node) === parent.body);
  };

  /** Whether the object literal `node` is gone when the call it is given to
   * returns: `render({ width, rows })` keeps no part of it as it is. */
  const isBrief = (node) => {
    if (!ts.isObjectLiteralExpression(node)) return false;
    const { parent } = wrapped(node);
    if (ts.isPropertyAssignment(parent)) return isBrief(parent.parent);
    if (!ts.isCallExpression(parent) && !ts.isNewExpression(parent)) return false;
    const param = checker.getResolvedSignature(parent)?.declaration?.parameters[parent.arguments.indexOf(wrapped(node))];
    if (param === undefined || !ts.isIdentifier(param.name)) return param !== undefined;
    const symbol = same(checker.getSymbolAtLocation(param.name));
    keptWhole ??= new Set(stores.flatMap(({ e }) => placesOf(e)).filter(({ path }) => path.length === 0).map(({ place }) => place));
    return !keptWhole.has(symbol);
  };
  let keptWhole;

  /** The value at the path `rest` of `e` where `e` is written in place:
   * `store` for `repo` of `{ repo: store }`. */
  const inLiteral = (e, rest) => {
    for (e = bare(e); rest.length > 0 && ts.isObjectLiteralExpression(e); rest = rest.slice(1)) {
      const own = e.properties.find((p) => p.name?.text === rest[0]);
      if (own === undefined || !(ts.isPropertyAssignment(own) || ts.isShorthandPropertyAssignment(own))) break;
      e = bare(ts.isPropertyAssignment(own) ? own.initializer : own.name);
    }
    return { e, rest };
  };

  /** Whether `e`, the value of `node` in an object literal, is what `...x`
   * before it has put there: `{ ...game, kills }` after `const kills =
   * game.kills`. */
  const isSpreadToo = (e, node) => {
    const { decl, steps } = ts.isIdentifier(bare(e)) ? declared(same(symbolOf(bare(e)))) : {};
    const from = bare(decl !== undefined && ts.isVariableDeclaration(decl) && decl.initializer && steps.length === 0
      && (ts.getCombinedNodeFlags(decl) & ts.NodeFlags.Const) !== 0 ? decl.initializer : e);
    return ts.isObjectLiteralExpression(node.parent) && ts.isPropertyAccessExpression(from) && from.name.text === node.name?.text
      && node.parent.properties.some((p) => ts.isSpreadAssignment(p) && p.pos < node.pos && bare(p.expression).getText() === bare(from.expression).getText());
  };

  // What a field holds is a copy where the rules make it: of a top-level
  // value, of what a call gives and of what its result has. An object that
  // gets from one name into a field in one function is before the eyes of
  // who converts that.
  const kept = new Map();
  for (const { e, field, at: first } of stores) {
    const type = checker.getNonNullableType(typeAt(e));
    if (unchangeable(type) || type.getCallSignatures().length > 0 || isObject(type) || isSpreadToo(e, first)) continue;
    const seen = new Set();
    const brief = isBrief(first.parent);
    const work = [{ e, at: first, rest: [], isGiven: isHandedOn(first.parent) }];
    for (const { e: given, at, rest: steps, isGiven } of work) {
      const { e, rest } = inLiteral(given, steps);
      if (unchangeable(checker.getNonNullableType(typeAt(e)))) continue; // text given to a parameter of any type
      const places = placesOf(e);
      const names = places.map((p) => p.place);
      for (const { place, path } of places) {
        const whole = [...path, ...rest];
        if ((isGiven || constItems.has(place.valueDeclaration)) && place !== field && !isMoved(place, at)) push(kept, place, { place: field, path: whole, at, name: bare(e), names, brief: brief && at === first });
        const { decl, steps: way } = declared(place);
        const unit = decl !== undefined && ts.isParameter(decl) ? units.get(decl.parent) : undefined;
        if (unit === undefined || seen.has(place)) continue;
        seen.add(place);
        const index = decl.parent.parameters.indexOf(decl);
        for (const { node } of changes().calls.get(unit) ?? []) {
          const argument = node.arguments?.[index];
          if (argument !== undefined) work.push({ e: argument, at: node, rest: [...way, ...whole], isGiven: true });
        }
      }
    }
  }
  const out = new Map();
  for (const [place, fields] of kept) {
    const made = place.valueDeclaration;
    const own = { place, path: [] };
    fields.forEach((one, i) => {
      const twice = one.names[0] === place && (again(homeOf(one.at), made) || isRepeated(one.at, made));
      const isShared = (counts) => isLost(one, own, made, counts) || (!one.brief && isLost(own, one, made, counts))
        || fields.some((other, j) => (i !== j || twice) && counts(other.at)
          && ((!other.brief && isLost(one, other, made, counts)) || (!one.brief && isLost(other, one, made, counts))));
      if (out.get(one.at)?.isRun) return;
      const isRun = runs(one.at) && isShared(runs);
      if (isRun || (!out.has(one.at) && isShared(() => true))) out.set(one.at, { node: one.at, name: one.name, field: one.place, isRun });
    });
  }
  readChanges();
  for (const [place, all] of ofCopies) {
    for (const change of all) {
      const read = usesAt(place).filter((use) => touches(change, [], use.path) && before(change.node, use.node, place.valueDeclaration));
      const isRun = runs(change.node) && read.some((use) => runs(use.node));
      if (read.length > 0) out.set(change.call, { node: change.call, name: change.call, field: place, isRun });
    }
  }

  // A function that stays holds a copy too, of what it uses of a parameter
  // (issue #232). `checkGiven` of callbacks.mjs has looked at the variable
  // that is given; here are the other names of the object, of the object it
  // is a part of, and the fields it is in.
  const calledWith = new Set();
  for (const { unit, index, uses } of holding) {
    for (const { node } of changes().calls.get(unit) ?? []) {
      const argument = node.arguments?.[index];
      if (argument === undefined || calledWith.has(node)) continue;
      const { e, rest } = inLiteral(argument, uses);
      if (unchangeable(typeAt(e))) continue;
      const places = placesOf(e);
      const one = { names: places.map((p) => p.place) };
      const isLater = (change, place) => !within(change.node, node) && before(node, change.node, place.valueDeclaration);
      const isChanged = places.some(({ place, path }) => changesAt(place).some((change) => isOf(change, one, place) && touches(change, path, rest) && isLater(change, place))
        || (kept.get(place) ?? []).some((held) => changesAt(held.place).some((change) => touches({ ...change, path: [...held.path, ...change.path] }, path, rest) && isLater(change, place))));
      if (!isChanged) continue;
      calledWith.add(node);
      out.set(node, { node, name: bare(e) });
    }
  }
  return [...out.values()];
}
