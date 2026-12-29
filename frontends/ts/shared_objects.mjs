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
/** How many questions about the order of two places are asked of one object,
 * and of all: past these an object is taken to be used later. */
const MAX_STEPS = 200_000;
const MAX_ALL_STEPS = 10 * MAX_STEPS;
/** Those that give a new array of the items, and those that give the array. */
const NEW_LIST = new Set(["map", "filter", "slice", "concat", "flat", "flatMap", "splice", "toSorted", "toReversed", "toSpliced", "with", "from", "of", "keys", "values", "entries"]);
const SAME_LIST = new Set(["sort", "reverse", "fill", "copyWithin"]);
/** Methods that the language calls: `${row}`, `JSON.stringify(row)`, `+row`. */
const BY_ITSELF = new Set(["toString", "toJSON", "valueOf"]);
/** How many names of one object, and steps of a path, are told apart: in
 * `const b = a.next; const c = b.next; ..` each name has those before it. */
const MAX_NAMES = 32;
/** How many functions that give what another one gives are followed. */
const MAX_NESTED = 200;

/** `[{ node, name, field, isRun }]`: where (`node`) an object, in the code
 * `name`, gets into the member `field`, one of them is changed later and the
 * other one is used after that, `isRun` where the program does so. Without
 * `field`: a call that gives it to a function that stays, or with `isAny` one
 * that gives any of too many objects to follow. `found` are the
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
  /** The functions and methods used as a value (`on(this.add)`), and by its
   * name and the type it is asked of where a method is called or, without a
   * call, given on: `command.run()` runs that of each class that may be, and
   * `command[name]()`, which has no name, any of them. */
  const values = new Set();
  const byType = new Map();
  /** `{ e, field, at }`: the expression `e` gets into the member `field`. */
  const stores = [];
  /** The same for a variable outside the function that sets it. */
  const moves = [];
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
  const calledOn = (of, name, call) => {
    const type = checker.getNonNullableType(of);
    if (!byType.has(name)) byType.set(name, new Map());
    push(byType.get(name), checker.getBaseConstraintOfType(type) ?? type, call);
  };
  const read = (node) => {
    if (ts.isTypeNode(node) || ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return;
    const name = ts.isIdentifier(node) && !isDeclared(node) ? node : isAccess(node) ? memberAt(node) : undefined;
    const symbol = name && same(ts.isIdentifier(node) ? symbolOf(node) : checker.getSymbolAtLocation(name));
    if (isAccess(node) && node.expression.kind !== SyntaxKind.SuperKeyword) {
      const { parent } = wrapped(node);
      calledOn(typeAt(node.expression), name?.text, ts.isCallExpression(parent) && parent.expression === wrapped(node) ? parent : undefined);
    }
    if (symbol !== undefined) {
      const e = wrapped(node);
      const isSet = ts.isBinaryExpression(e.parent) && e.parent.left === e && e.parent.operatorToken.kind === SyntaxKind.EqualsToken;
      push(isSet ? sets : reads, symbol, node);
      const isCalled = (ts.isCallExpression(e.parent) || ts.isNewExpression(e.parent)) && e.parent.expression === e;
      if (!isCalled) values.add(symbol);
    }
    if (ts.isBindingElement(node) && ts.isObjectBindingPattern(node.parent)) {
      const key = node.propertyName ?? node.name;
      if (ts.isIdentifier(key)) {
        push(reads, same(checker.getPropertyOfType(typeAt(node.parent), key.text)), node.name);
        calledOn(typeAt(node.parent), key.text, undefined);
      }
    }
    if (ts.isPropertyDeclaration(node) && node.initializer && !constItems.has(node)) store(node.initializer, checker.getSymbolAtLocation(node.name), node.initializer);
    if (ts.isParameter(node) && ts.isIdentifier(node.name) && ts.isParameterPropertyDeclaration(node, node.parent)) {
      const field = checker.getSymbolsOfParameterPropertyDeclaration(node, node.name.text).find(isMember);
      store(node.name, field, node);
    }
    if (ts.isBinaryExpression(node) && SETS.has(node.operatorToken.kind)) {
      const target = bare(node.left);
      if (isAccess(target) && memberAt(target)) store(node.right, checker.getSymbolAtLocation(memberAt(target)), node);
      const to = ts.isIdentifier(target) ? same(symbolOf(target)) : undefined;
      if (to?.valueDeclaration && !within(to.valueDeclaration, ts.findAncestor(node, ts.isFunctionLike))) moves.push({ e: node.right, field: to, at: node });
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
  /** Where the method `decl` of a class may be called on a value that a type
   * describes, an interface or a class above; `undefined` is among them where
   * that is not known: it is given on, or code outside the program calls it. */
  const callsByType = (decl) => {
    const cls = decl.parent;
    if (!ts.isClassLike(cls) || (ts.getCombinedModifierFlags(decl) & ts.ModifierFlags.Static)) return [];
    // `for .. of` asks for the next item of what `[Symbol.iterator]()` gives.
    const isNext = decl.name.text === "next" && checker.getPropertyOfType(checker.getSignatureFromDeclaration(decl)?.getReturnType(), "done") !== undefined;
    if (ts.isComputedPropertyName(decl.name) || BY_ITSELF.has(decl.name.text) || isNext) return [undefined];
    const above = [...ts.getEffectiveImplementsTypeNodes(cls) ?? [], ts.getEffectiveBaseTypeNode(cls)].filter((type) => type !== undefined)
      .map((type) => checker.getPropertyOfType(typeAt(type), decl.name.text));
    if (above.some((member) => member !== undefined && !isHere(member))) return [undefined];
    const byKey = [...byType.get(undefined) ?? []].filter(([type]) => checker.getPropertyOfType(type, decl.name.text) !== undefined);
    return [...byType.get(decl.name.text) ?? [], ...byKey].filter(([type]) => cls.typeParameters !== undefined || checker.isTypeAssignableTo(typeAt(cls), type)).flatMap(([, calls]) => calls);
  };
  /** Where a function is called, undefined where that is not known. */
  const known = new Map();
  const callsOf = (home) => {
    if (known.has(home)) return known.get(home);
    const call = wrapped(home).parent;
    let calls;
    const isEach = ts.isCallExpression(call) && ts.isPropertyAccessExpression(call.expression) && EACH.has(call.expression.name.text)
      && !sources.includes(checker.getResolvedSignature(call)?.declaration?.getSourceFile()); // one of the program may keep the callback
    if (ts.isCallExpression(call) && (call.expression === wrapped(home) || isEach)) calls = [call];
    else if (units.has(home)) {
      const decl = ts.isVariableDeclaration(home.parent) || ts.isPropertyDeclaration(home.parent) ? home.parent : home;
      const symbol = decl.name && same(checker.getSymbolAtLocation(decl.name));
      const isMade = ts.isConstructorDeclaration(home) || ts.isClassDeclaration(home);
      const all = new Set([...(changes().calls.get(units.get(home)) ?? []).map(({ node }) => node), ...isMade ? [] : callsByType(decl)]);
      if (isMade || !(values.has(symbol) || all.has(undefined) || ts.isAccessor(home))) calls = [...all];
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
  /** For each `made`: what is known to run before what, and what is not, and
   * how many questions that took. */
  const answers = new Map();
  const has = (pairs, a, b) => pairs.get(a)?.has(b) === true;
  const put = (pairs, a, b) => {
    if (!pairs.has(a)) pairs.set(a, new Set());
    pairs.get(a).add(b);
  };
  /** Whether `first` may run before `second`, both on the object of the
   * variable, or the member, that `made` declares: goes up the calls of the
   * two functions until both are in one. */
  const before = (first, second, made) => {
    if (!answers.has(made)) answers.set(made, { yes: new Map(), no: new Map(), steps: 0 });
    const known = answers.get(made);
    const isBefore = has(known.yes, first, second) || goesUp(first, second, made, known);
    if (isBefore) put(known.yes, first, second);
    return isBefore;
  };
  const goesUp = (first, second, made, known) => {
    const [seen, work] = [new Map(), []];
    const ask = (a, b) => {
      if (has(known.no, a, b) || has(seen, a, b)) return;
      put(seen, a, b);
      work.push([a, b]);
    };
    ask(first, second);
    for (const [a, b] of work) {
      if (++known.steps > MAX_STEPS || ++steps > MAX_ALL_STEPS || has(known.yes, a, b)) return true;
      const [one, other] = [homeOf(a), homeOf(b)];
      if (one === other) {
        // In `new App().run()` the object is made before the method runs.
        if (order.follows(a, b, made) || again(one, made)) return true;
      } else if (ts.isSourceFile(one) && ts.isSourceFile(other)) {
        if (other !== made?.getSourceFile()) return true;
      } else {
        // A callback in the function of a local variable has the one of that run of it.
        const isInside = within(other, one) && isLocal(made, one);
        const up = !isInside && (outsideOf(one).has(other) || ts.isSourceFile(other));
        if (!up && isLocal(made, other)) { // another call of `other` has a variable of its own
          if (isLoose(one)) return true;
          continue;
        }
        const calls = callsOf(up ? one : other);
        if (calls === undefined) return true;
        for (const call of calls) if (up) ask(call, b); else ask(a, call);
      }
    }
    for (const [a, b] of work) put(known.no, a, b);
    return false;
  };

  // ------------------------------------------------- the places of one object

  /** The places the object of `e` is in, the nearest name first: `{ place,
   * path }`, the symbol of a variable, a top-level value or a member of
   * `this`, and the way from there. An object that no name tells is known by
   * the member it is read from. */
  const THIS = {};
  /** The part at `path` of what is at `p`. */
  const further = (p, path) => ({ ...p, path: shortened([...p.path, ...path]), isList: p.isList && path.length === 0, isMade: p.isMade && path.length === 0 });
  /** A long path ends in some part of what its first steps lead to. */
  const shortened = (path) => (path.length > MAX_NAMES ? [...path.slice(0, MAX_NAMES), "*"] : path);
  /** The steps that two paths have in common, and some part from there on
   * where they part. */
  const common = (one, other) => {
    const i = one.findIndex((step, i) => step !== other[i]);
    return i === -1 && one.length === other.length ? one : [...one.slice(0, i === -1 ? one.length : i), "*"];
  };
  /** The names `all` before one that has the object too. Of many the nearest
   * are kept, and where the object comes from (`isCut`), which is no name that
   * only stands between (`isBetween`; one of a new array does for its items,
   * but not for the array, `isListOf`): once for each place,
   * however many ways lead there. A variable that has one of too many objects,
   * or a call that gives one, is refused (`tooMany`) where one is changed or
   * goes into a field (`felt`). */
  const tooMany = new Set();
  const felt = new Set();
  const feel = (all) => {
    for (const { place, copy } of all) for (const at of [place.valueDeclaration, copy]) if (tooMany.has(at)) felt.add(at);
  };
  const cut = (all, decl) => {
    if (all.length <= MAX_NAMES) return all;
    const starts = new Map();
    for (const p of all.slice(MAX_NAMES)) {
      if (p.isBetween && !(p.isListOf && p.path.length === 0)) continue;
      if (!starts.has(p.place)) starts.set(p.place, new Map());
      const known = starts.get(p.place).get(p.copy);
      starts.get(p.place).set(p.copy, { ...p, path: known ? common(known.path, p.path) : p.path, isCut: true });
    }
    const from = [...starts.values()].flatMap((by) => [...by.values()]);
    if (from.length > MAX_NAMES) tooMany.add(decl);
    return [...all.slice(0, MAX_NAMES), ...from.slice(0, MAX_NAMES)];
  };
  const placesOf = (e) => placesAt(e).filter(({ place }) => place !== THIS);
  const placesAt = (e) => {
    e = bare(e);
    const inside = (from, path = ["*"]) => placesAt(from).map((p) => further(p, path));
    if (e.kind === SyntaxKind.ThisKeyword) return [{ place: THIS, path: [] }];
    if (ts.isConditionalExpression(e)) return anyOf([e.whenTrue, e.whenFalse]);
    if (ts.isBinaryExpression(e)) return EITHER.has(e.operatorToken.kind) ? anyOf([e.left, e.right]) : [];
    if (isAccess(e)) {
      const field = memberAt(e) && same(checker.getSymbolAtLocation(memberAt(e)));
      if (constItems.has(field?.valueDeclaration)) return [{ place: field, path: [] }];
      if (field === undefined) return inside(e.expression);
      // A member the library names. `next().value` is the element itself.
      if (!isHere(field)) return inside(e.expression, field.name === "value" ? [] : [stepOf(e)]);
      if (field.flags & (ts.SymbolFlags.Accessor | ts.SymbolFlags.Method)) return [];
      const all = placesAt(e.expression).map((p) => (p.place === THIS ? { place: field, path: [] } : further(p, [stepOf(e)])));
      return all.length > 0 ? all : [{ place: field, path: [] }];
    }
    if (ts.isArrayLiteralExpression(e)) return inNewList(e.elements);
    if (ts.isCallExpression(e)) {
      const listed = placesOfList(e);
      if (listed !== undefined) return listed;
      const copied = once(ofCalls, e, e, () => cut(copiesOf(e), e));
      if (copied.length > 0) return copied;
      const given = topLevelOf(e).filter((p) => !p.copy && !p.taken).map((p) => ({ place: symbolFor(p.root), path: p.key === undefined ? [] : ["*"] }));
      const callee = bare(e.expression);
      const isPart = isAccess(callee) && !units.has(checker.getResolvedSignature(e)?.declaration)
        && (ts.isPropertyAccessExpression(callee) ? ELEMENT_OF.has(callee.name.text) : callee.argumentExpression.getText() === "Symbol.iterator");
      return isPart && given.length === 0 ? inside(callee.expression) : given;
    }
    if (!ts.isIdentifier(e)) return [];
    const symbol = same(symbolOf(e));
    if (!symbol?.declarations?.length) return []; // `undefined` is no variable that all who write it share
    if (!ofNames.has(symbol)) for (const each of namesBefore(symbol)) once(ofNames, each, declared(each).decl, () => placesOfName(each));
    return ofNames.get(symbol);
  };
  /** The places of one of `values`: `isPartly` where it may be another object. */
  const anyOf = (values) => {
    const found = values.filter((e) => !unchangeable(typeAt(e))).map((e) => placesAt(ts.isSpreadElement(e) ? e.expression : e));
    const isPartly = found.some((places) => places.every((p) => p.isMade));
    return found.flat().map((p) => ({ ...p, isPartly: isPartly || p.isPartly }));
  };
  /** The places of what is in a new array (`isMade`) of the values `items`. */
  const inNewList = (items) => anyOf(items).map((p) => ({ ...further(p, ["*"]), isMade: true }));
  /** The same for a call of a method of an array that gives one of its items,
   * or the array itself (`rows.sort()`). */
  const placesOfList = (call) => {
    const callee = bare(call.expression);
    if (!ts.isPropertyAccessExpression(callee) || isHere(checker.getSymbolAtLocation(callee.name) ?? {}) || !checker.isArrayType(typeAt(call))) return undefined;
    const [on, name, given] = [callee.expression, callee.name.text, call.arguments];
    if (ts.isIdentifier(on) && ["Array", "Object"].includes(on.text)) return name === "from" && given.length > 1 ? inNewList(resultsOf(bare(given[1]))) : NEW_LIST.has(name) ? inNewList(given) : undefined;
    if (!isOfList(callee)) return undefined;
    if (SAME_LIST.has(name)) return placesAt(on);
    if (name === "map" || name === "flatMap") return inNewList(given.length > 0 && ts.isFunctionLike(bare(given[0])) ? resultsOf(bare(given[0])) : []);
    return NEW_LIST.has(name) ? inNewList([on, ...["concat", "with", "toSpliced"].includes(name) ? given : []]) : undefined;
  };
  /** Those of a variable and of what a call gives, each followed once. */
  const ofNames = new Map();
  const ofCalls = new Map();
  let nested = 0;
  const once = (known, key, node, find) => {
    if (known.has(key)) return known.get(key);
    known.set(key, []); // `let at = at.next` names itself
    if (nested >= MAX_NESTED) felt.add(node ?? key.valueDeclaration);
    else {
      nested += 1;
      known.set(key, find());
      nested -= 1;
    }
    return known.get(key);
  };
  /** `symbol`, after the variables that what it is a name for begins with: a
   * chain of names may be longer than calls can be nested. */
  const namesBefore = (symbol) => {
    const [seen, work] = [new Set([symbol]), [symbol]];
    const begin = (e) => {
      if (e === undefined) return;
      e = bare(e);
      if (isAccess(e)) begin(e.expression);
      else if (ts.isConditionalExpression(e)) [e.whenTrue, e.whenFalse].forEach(begin);
      else if (ts.isBinaryExpression(e)) [e.left, e.right].forEach(begin);
      else if (ts.isCallExpression(e)) [e.expression, ...e.arguments].forEach(begin);
      else if (ts.isIdentifier(e)) {
        const name = same(symbolOf(e));
        if (name === undefined || seen.has(name) || ofNames.has(name)) return;
        seen.add(name);
        work.push(name);
      }
    };
    for (const each of work) {
      const { decl } = declared(each);
      if (decl !== undefined && ts.isVariableDeclaration(decl)) begin(ts.isForOfStatement(decl.parent.parent) ? decl.parent.parent.expression : decl.initializer);
    }
    return work.reverse();
  };
  const placesOfName = (symbol) => {
    const { decl, steps: way } = declared(symbol);
    const own = [{ place: symbol, path: [] }];
    /** `own`, and what it is a name for. */
    const inside = (from, path) => {
      const all = placesAt(from).map((p) => further(p, path));
      const isBetween = all.length > 0 && all.every((p) => p.copy === undefined && !p.isPartly);
      return [{ ...own[0], isBetween, isListOf: all.length > 0 && all.every((p) => p.isMade) }, ...cut(all.map((p) => ({ ...p, isPartly: false })), decl)];
    };
    if (decl !== undefined && ts.isVariableDeclaration(decl)) {
      if (ts.isForOfStatement(decl.parent.parent)) return inside(decl.parent.parent.expression, ["*", ...way]);
      return decl.initializer && !constItems.has(decl) ? inside(decl.initializer, way) : own;
    }
    const call = decl !== undefined && ts.isParameter(decl) ? wrapped(decl.parent).parent : undefined;
    if (call !== undefined && ts.isCallExpression(call) && ts.isPropertyAccessExpression(call.expression) && EACH.has(call.expression.name.text)) {
      return inside(call.expression.expression, ["*", ...way]);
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
  const copiesOf = (call) => {
    const decl = checker.getResolvedSignature(call)?.declaration;
    const name = memberAt(bare(call.expression));
    const held = units.has(decl) || !name ? [] : functions.get(same(checker.getSymbolAtLocation(name))) ?? [];
    const given = (fn, e) => placesAt(e).flatMap((p) => {
      const { decl: of, steps: way } = declared(p.place); // `x` of a parameter `{ x }` too
      const index = fn.parameters.indexOf(of);
      if (index === -1) return [{ ...p, given: p.given ?? wholeOf(e) }];
      const argument = call.arguments?.[index];
      if (argument === undefined) return [];
      const { e: part, rest } = inLiteral(argument, [...way, ...p.path]);
      return placesAt(part).map((from) => further(from, rest));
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
  /** Whether `e` is an array or an object that was made for it
   * (`this.rows.filter(..)`, `{ ...row }`): sorting it, or setting a field of
   * it, changes nothing in where its items come from. With `items`, whether
   * all of its items are. */
  const isNew = (e, items = false, depth = 0) => {
    e = bare(e);
    const goOn = (at, itemsOf = items) => isNew(at, itemsOf, depth + 1);
    if (depth > MAX_NAMES) return false;
    if (ts.isArrayLiteralExpression(e)) return !items || e.elements.every((item) => (ts.isSpreadElement(item) ? goOn(item.expression, true) : goOn(item, false)));
    if (ts.isObjectLiteralExpression(e) || ts.isNewExpression(e)) return !items;
    if (ts.isConditionalExpression(e)) return goOn(e.whenTrue) && goOn(e.whenFalse);
    if (ts.isElementAccessExpression(e)) return !items && goOn(e.expression, true); // `rows[0]`
    if (ts.isIdentifier(e)) {
      const symbol = same(symbolOf(e));
      const { decl, steps } = symbol?.declarations?.length ? declared(symbol) : {};
      if (decl === undefined || steps.length > 0 || sets.has(symbol)) return false;
      if (ts.isVariableDeclaration(decl)) {
        return ts.isForOfStatement(decl.parent.parent) ? !items && goOn(decl.parent.parent.expression, true) : decl.initializer !== undefined && goOn(decl.initializer);
      }
      const call = ts.isParameter(decl) && decl.parent.parameters[0] === decl ? wrapped(decl.parent).parent : undefined; // `rows.forEach((row) => ..)`
      return !items && call !== undefined && ts.isCallExpression(call) && ts.isPropertyAccessExpression(call.expression) && EACH.has(call.expression.name.text)
        && isOfList(call.expression) && goOn(call.expression.expression, true);
    }
    if (!ts.isCallExpression(e) || !ts.isPropertyAccessExpression(e.expression)) return false;
    const { name: { text: name }, expression: on } = e.expression;
    if (["find", "findLast", "at"].includes(name) && isOfList(e.expression)) return !items && goOn(on, true);
    if (!checker.isArrayType(typeAt(e)) || isHere(checker.getSymbolAtLocation(e.expression.name) ?? {})) return false;
    if (SAME_LIST.has(name)) return goOn(on);
    if (!items) return NEW_LIST.has(name);
    if (!isOfList(e.expression)) return false;
    if (name === "map") return e.arguments.length > 0 && ts.isFunctionLike(bare(e.arguments[0])) && resultsOf(bare(e.arguments[0])).every((given) => goOn(given, false));
    return ["filter", "slice", "toSorted", "toReversed", "splice"].includes(name) && goOn(on);
  };
  /** Whether the method `rows.filter` is that of an array. */
  const isOfList = (method) => checker.isArrayType(checker.getNonNullableType(typeAt(method.expression)));
  /** Every change of the object at a place, by whatever name, for the
   * `wanted` places: those that somebody else has the object of too. */
  let changed;
  const wanted = new Set();
  /** Those of what a call gave a copy of. */
  const ofCopies = new Map();
  const readChanges = () => {
    if (changed === undefined) {
      changed = new Map();
      for (const { e, node, part, anew } of changes().read) {
        const isItself = part.length === 0 || (anew && part.length === 1); // `rows.sort()`, `rows[0] = row`: no item changes
        const [places, members] = [placesOf(e), isItself && isNew(e) ? [] : membersOf(e)];
        let by;
        const add = (at, path, isCut) => {
          if (!wanted.has(at)) return;
          by ??= new Set([...places.map((p) => p.place), ...members.map(({ member }) => same(member))]);
          push(changed, at, { node, path: [...path, ...part], anew, by, isCut });
        };
        for (const { member, path } of members) add(same(member), path);
        for (const { place: at, path, copy, given, isList, isMade, isCut } of places) {
          if ((isList || isMade) && isItself) continue; // the new array changes, not what is in it
          if (isCut) feel(places);
          if (copy !== undefined) push(ofCopies, at, { node, path: [...path, ...part], anew, call: copy, given });
          else if (!isField(at) || !members.some(({ member }) => same(member) === at)) add(at, path, isCut);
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
  const isOf = (change, one, place) => change.isCut || one.isCut || one.names.find((name) => change.by.has(name)) === place;

  /** What is known of an object that a call gave: `copy`, the call, `given`,
   * what the function gives, and in `isNew` whether it makes another one each
   * time (`const lines = []; return [lines];`). */
  const fromCall = ({ place, copy, given }) => ({
    copy, given, isNew: given !== undefined && isLocal(place.valueDeclaration, ts.findAncestor(given, ts.isFunctionLike)),
  });
  /** Whether two places may hold one object: not what two calls have made. */
  const isOne = (one, other) => !one.isNew || !other.isNew || one.copy === other.copy;
  /** Whether `node` may run once the place `one` has the object, which is
   * after the code of the function that gave it. */
  const isAfter = (one, node, made) => (one.at === undefined || before(one.at, node, made)) && (one.given === undefined || before(one.given, node, made));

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
        && isAfter(other, change.node, made)
        && seen.some((use) => isAfter(one.at === undefined ? one : { ...one, at: wholeOf(one.at) }, use.node, made) && before(change.node, use.node, made));
    });
  };

  /** The literal, or the call, that the value `node` is a part of: nobody
   * has the field `lines` of `{ lines, size: lines.length }` before all of
   * it is made. */
  const wholeOf = (node) => {
    for (let e = wrapped(node); ; e = wrapped(e.parent)) {
      const { parent } = e;
      if ((ts.isCallExpression(parent) || ts.isNewExpression(parent)) && parent.expression !== e) return parent;
      if (!ts.isObjectLiteralElement(parent) && !ts.isObjectLiteralExpression(parent) && !ts.isArrayLiteralExpression(parent)) return e;
    }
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

  /** Whether the type of the variable or member `place` tells that no code
   * can change what is at `path` of it: the text `table.schema`, though
   * `table.schema ?? none` may be of any type, and `NaN`. */
  const isFixed = (place, path) => {
    let types = [checker.getTypeOfSymbol(place)];
    for (const step of path) {
      const next = [];
      for (const type of types.flatMap((each) => (each.isUnion() ? each.types : [each]))) {
        const member = checker.getPropertyOfType(type, step);
        if (member !== undefined) next.push(checker.getTypeOfSymbol(member));
        else if (!unchangeable(type)) return false; // an element, or a member that only a check has shown
      }
      types = next;
    }
    return types.length > 0 && types.every((type) => unchangeable(checker.getNonNullableType(type)));
  };

  // What a field holds is a copy where the rules make it: of a top-level
  // value, of what a call gives and of what its result has. An object that
  // gets from one name into a field in one function is before the eyes of
  // who converts that.
  const kept = new Map();
  // Those matter too where the function also gives the object to its caller:
  // `last = lines; return { lines };`.
  const besides = new Map();
  for (const { e, field, at } of moves) {
    const places = placesOf(e);
    if (places.some((p) => p.isCut && !p.isMade)) feel(places);
    for (const p of places) {
      if (p.place !== field && !p.isMade && !isFixed(p.place, p.path)) push(besides, p.place, { place: field, path: p.path, at, names: places.map((p) => p.place), isCut: p.isCut, ...fromCall(p) });
    }
  }
  for (const { e, field, at: first } of stores) {
    const type = checker.getNonNullableType(typeAt(e));
    // A value of any type is text where the program says that text goes there.
    const asked = checker.getContextualType(e);
    if (isFixed(field, []) || (asked !== undefined && unchangeable(checker.getNonNullableType(asked)))) continue;
    if (unchangeable(type) || type.getCallSignatures().length > 0 || isObject(type) || isSpreadToo(e, first)) continue;
    const seen = new Set();
    const brief = isBrief(first.parent);
    const work = [{ e, at: first, rest: [], isGiven: isHandedOn(first.parent) }];
    for (const { e: given, at, rest: steps, isGiven } of work) {
      const { e, rest } = inLiteral(given, steps);
      if (unchangeable(checker.getNonNullableType(typeAt(e)))) continue; // text given to a parameter of any type
      const places = placesOf(e);
      const names = places.map((p) => p.place);
      for (const p of places) {
        const { place, path, isCut } = p;
        if (p.isMade && rest.length === 0) continue; // a field with an array of its own
        if (isCut) feel(places);
        const whole = [...path, ...rest];
        if (isFixed(place, whole)) continue;
        const by = { ...fromCall(p), isCut };
        if ((isGiven || constItems.has(place.valueDeclaration)) && place !== field && !isMoved(place, at)) push(kept, place, { place: field, path: whole, at, name: bare(e), names, ...by, brief: brief && at === first });
        else if (at === first && place !== field && !isMoved(place, at)) push(besides, place, { place: field, path: whole, at, names, ...by });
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
  // A function that stays holds a copy too, of what it uses of a parameter
  // (issue #232).
  const taken = holding.flatMap(({ unit, index, uses }) => (changes().calls.get(unit) ?? []).flatMap(({ node }) => {
    const argument = node.arguments?.[index];
    if (argument === undefined) return [];
    const { e, rest } = inLiteral(argument, uses);
    return unchangeable(typeAt(e)) ? [] : [{ node, e, rest, places: placesOf(e).filter((p) => !p.isMade || rest.length > 0) }];
  }));
  for (const { places } of taken) {
    if (places.some((p) => p.isCut)) feel(places);
    for (const { place } of places) wanted.add(place);
  }
  for (const [place, all] of [...kept, ...besides]) for (const at of [place, ...all.map((one) => one.place)]) wanted.add(at);

  const out = new Map();
  for (const [place, fields] of kept) {
    const made = place.valueDeclaration;
    const own = { place, path: [] };
    const all = [...fields, ...besides.get(place) ?? []];
    fields.forEach((one, i) => {
      const twice = one.names[0] === place && (again(homeOf(one.at), made) || isRepeated(one.at, made));
      const isShared = (counts) => isLost(one, own, made, counts) || (!one.brief && isLost(own, one, made, counts))
        || all.some((other, j) => (i !== j || twice) && counts(other.at) && isOne(one, other)
          && ((!other.brief && isLost(one, other, made, counts)) || (!one.brief && isLost(other, one, made, counts))));
      if (out.get(one.at)?.isRun) return;
      const isRun = runs(one.at) && isShared(runs);
      if (isRun || (!out.has(one.at) && isShared(() => true))) out.set(one.at, { node: one.at, name: one.name, field: one.place, isRun });
    });
  }
  readChanges();
  for (const [place, all] of ofCopies) {
    const made = place.valueDeclaration;
    const others = [{ place, path: [] }, ...kept.get(place) ?? [], ...besides.get(place) ?? []];
    for (const change of all) {
      const one = fromCall({ place, copy: change.call, given: change.given });
      for (const other of others) {
        if (out.get(change.call)?.isRun) break;
        if (!isOne(one, other) || !isAfter(other, change.node, one.isNew ? change.call : made)) continue;
        const read = usesAt(other.place).filter((use) => touches(change, other.path, use.path) && isAfter(one, use.node, made) && before(change.node, use.node, made));
        const isRun = runs(change.node) && read.some((use) => runs(use.node));
        if (read.length > 0) out.set(change.call, { node: change.call, name: change.call, field: other.place, isRun });
      }
    }
  }

  // `checkGiven` of callbacks.mjs has looked at the variable that is given to
  // such a function; here are the other names of the object, of the object it
  // is a part of, and the fields it is in.
  const calledWith = new Set();
  for (const { node, e, rest, places } of taken) {
    if (calledWith.has(node)) continue;
    const one = { names: places.map((p) => p.place) };
    const isLater = (change, place) => !within(change.node, node) && before(node, change.node, place.valueDeclaration);
    const isChanged = places.some(({ place, path }) => changesAt(place).some((change) => isOf(change, one, place) && touches(change, path, rest) && isLater(change, place))
      || (kept.get(place) ?? []).some((held) => changesAt(held.place).some((change) => touches({ ...change, path: [...held.path, ...change.path] }, path, rest) && isLater(change, place))));
    if (!isChanged) continue;
    calledWith.add(node);
    out.set(node, { node, name: bare(e) });
  }
  for (const decl of felt) if (decl !== undefined) out.set(decl, { node: decl, name: decl.name ?? decl, isRun: runs(decl), isAny: true });
  return [...out.values()];
}
