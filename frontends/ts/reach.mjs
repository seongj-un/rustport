// Which functions the program can run (issue #263).
//
// A stop for local time or locale data counts only in code that runs, so
// every function that may run has to be found: also the methods a call
// does not name, because it goes through an interface, a parent class, a
// value or the language itself. A function counted without reason can only
// stop a conversion; one left out would let a difference pass as a note.

import ts from "typescript";

/** Methods the language calls by itself: for a text, `JSON.stringify`,
 * arithmetic, `await` and `for..of`. Its other ones have computed names. */
const CALLED_BY_LANGUAGE = new Set(["toString", "toLocaleString", "valueOf", "toJSON", "then", "next", "return", "throw"]);
const ANY = ts.TypeFlags.Any | ts.TypeFlags.Unknown;
/** Types whose values may have members the checker does not name. */
const OPEN = ANY | ts.TypeFlags.NonPrimitive | ts.TypeFlags.TypeParameter | ts.TypeFlags.IndexedAccess | ts.TypeFlags.Conditional
  | ts.TypeFlags.Substitution;
const isStatic = (member) => (ts.getCombinedModifierFlags(member) & ts.ModifierFlags.Static) !== 0;

/** Whether an object literal is what an assignment takes apart
 * (`({ now: f } = clock)`), not a new object. */
function isTakenApart(node) {
  let child = node;
  for (let { parent } = node; parent !== undefined; child = parent, { parent } = parent) {
    if (ts.isBinaryExpression(parent)) {
      return parent.operatorToken.kind === ts.SyntaxKind.EqualsToken && parent.left === child;
    }
    if (ts.isForOfStatement(parent)) return parent.initializer === child;
    if (!ts.isParenthesizedExpression(parent) && !ts.isPropertyAssignment(parent) && !ts.isSpreadElement(parent)
      && !ts.isObjectLiteralExpression(parent) && !ts.isArrayLiteralExpression(parent)) return false;
  }
  return false;
}

/** The units that can run when the program does. `topLevel` lists the code
 * that runs by itself as `{ code, calls }`, `calls` being the units it
 * names; `units` and the helpers are those of `extract.mjs`. */
export function reachedUnits({ checker, units, topLevel, isProjectFile, namedSymbol, targetSymbol, constructionUnit }) {
  // The unit of `static now = () => ..` is the function the field holds.
  const members = [...units.keys()].map((decl) => (ts.isPropertyDeclaration(decl.parent) ? decl.parent : decl))
    .filter((decl) => ts.isClassLike(decl.parent) && (ts.isMethodDeclaration(decl) || ts.isAccessor(decl) || ts.isPropertyDeclaration(decl)));

  const byName = Map.groupBy(members, (decl) => decl.name.text);
  const answered = new Map();
  const NONE = [];

  const parentOf = (cls) => cls.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword)?.types[0];
  /** Whether the class extends, itself or above, something the checker
   * does not know (a class of a package). */
  const isBelowUnknown = (cls) => {
    for (let at = cls, i = 0; i < 32; i++) {
      const parent = parentOf(at)?.expression;
      if (parent === undefined) return false;
      const type = checker.getTypeAtLocation(parent);
      const declarations = type.symbol?.declarations ?? [];
      const next = declarations.find(ts.isClassLike);
      if (next === undefined || !isProjectFile(next.getSourceFile())) {
        return (type.flags & ANY) !== 0 || declarations.length === 0 || declarations.some((d) => isProjectFile(d.getSourceFile()));
      }
      at = next;
    }
    return true;
  };
  /** Whether code outside the program may call `decl` by itself: it takes
   * the place of a method of the library (`set` of a class below `Map`),
   * or its class extends one the checker does not know. */
  const isCalledFromOutside = (decl) => {
    const parent = parentOf(decl.parent);
    if (parent === undefined) return false;
    if (isBelowUnknown(decl.parent)) return true;
    const type = checker.getTypeAtLocation(isStatic(decl) ? parent.expression : parent);
    return checker.getPropertyOfType(type, decl.name.text)?.declarations?.some((d) => !isProjectFile(d.getSourceFile())) === true;
  };

  /** The names of all members of the class `decl` is in, on its side
   * (static or not); `undefined` when the class extends something the
   * checker does not know. */
  const known = new Map();
  const siblings = (decl) => {
    if (known.has(decl)) return known.get(decl);
    const cls = decl.parent;
    const type = isStatic(decl) ? checker.getTypeOfSymbolAtLocation(cls.symbol, cls) : checker.getDeclaredTypeOfSymbol(cls.symbol);
    const names = isBelowUnknown(cls) ? undefined : new Set(checker.getPropertiesOfType(type).map((p) => p.escapedName));
    known.set(decl, names);
    return names;
  };

  /** The methods that `name` of a value of type `whole` may be. A class of
   * the program and a type of the library stand for the classes that have
   * all their members; an interface or `any` stands for every class. */
  const methodsOf = (whole, name) => {
    if (!byName.has(name)) return NONE;
    if (!answered.has(whole)) answered.set(whole, new Map());
    const answers = answered.get(whole);
    if (!answers.has(name)) answers.set(name, methodsNamed(whole, name, byName.get(name)));
    return answers.get(name);
  };
  const methodsNamed = (whole, name, named) => {
    const type = checker.getApparentType(checker.getNonNullableType(whole));
    if (type.isUnion()) return type.types.flatMap((t) => methodsOf(t, name));
    const declared = checker.getPropertyOfType(type, name)?.declarations ?? [];
    if (declared.length === 0 || declared.some((d) => isProjectFile(d.getSourceFile()) && !ts.isClassLike(d.parent))) return named;
    const needed = checker.getPropertiesOfType(type).filter((p) => (p.flags & ts.SymbolFlags.Optional) === 0);
    return named.filter((decl) => {
      const names = siblings(decl);
      return names === undefined || needed.every((p) => names.has(p.escapedName));
    });
  };
  /** The same for `whole[key]`: a number names no method but `0() {}`, and
   * a key only the running program knows may name any. */
  const methodsAt = (whole, key) => {
    const at = checker.getTypeAtLocation(key);
    const keys = at.isUnion() ? at.types : [at];
    if (keys.every((k) => k.isStringLiteral())) return keys.flatMap((k) => methodsOf(whole, k.value));
    if (keys.every((k) => (k.flags & ts.TypeFlags.NumberLike) !== 0)) return members.filter((decl) => /^\d+$/.test(decl.name.text));
    return methodsAtAnyKey(whole);
  };
  const methodsAtAnyKey = (whole) => {
    const type = checker.getNonNullableType(whole);
    const properties = checker.getPropertiesOfType(checker.getApparentType(type));
    const all = type.isUnionOrIntersection() ? type.types : [type];
    if (properties.length === 0 || all.some((t) => (t.flags & OPEN) !== 0 || checker.getIndexInfosOfType(t).some((i) => i.keyType !== checker.getNumberType()))) return members;
    return properties.flatMap((p) => methodsOf(type, p.name));
  };

  /** What a module exports, through the modules it exports as a whole. */
  const exportsOf = (module, seen = new Set()) => {
    if (seen.has(module)) return [];
    seen.add(module);
    return checker.getExportsOfModule(module).map(targetSymbol).flatMap((s) => (isModule(s) ? exportsOf(s, seen) : [s]));
  };
  const isModule = (symbol) => symbol !== undefined && (symbol.flags & ts.SymbolFlags.ValueModule) !== 0;
  /** What may run when somebody has `symbol`: the constructor of a class,
   * a function, or anything a module exports. */
  const unitsOf = (symbol) => (isModule(symbol) ? exportsOf(symbol) : [symbol]).flatMap((s) => {
    const decl = s?.valueDeclaration;
    if (decl === undefined) return [];
    if (ts.isClassDeclaration(decl)) return constructionUnit(decl) ?? [];
    return (ts.isVariableDeclaration(decl) ? decl.initializer : decl) ?? [];
  });
  /** Whether a static method uses `this`, the class it is called on
   * (`static make() { return new this(); }`). */
  const usesThis = (node) => node.kind === ts.SyntaxKind.ThisKeyword || ts.forEachChild(node, usesThis) === true;

  /** What may run later because `id` is used as a value: the constructor
   * of the class it names, or anything the module it names exports
   * (`import * as commands`). */
  const heldBy = (id) => {
    const { parent } = id;
    const symbol = targetSymbol(namedSymbol(id));
    if (ts.isPropertyAccessExpression(parent) && parent.expression === id) {
      const method = checker.getSymbolAtLocation(parent.name)?.valueDeclaration;
      return method !== undefined && ts.isMethodDeclaration(method) && isStatic(method) && usesThis(method) ? unitsOf(symbol) : [];
    }
    if (ts.isBinaryExpression(parent) && parent.operatorToken.kind === ts.SyntaxKind.InstanceOfKeyword) return [];
    return unitsOf(symbol);
  };

  /** What a function of the library may call on the object `argument` it is
   * given: the methods its parameter names (`get` of `new Proxy(x, h)`). */
  const taken = new Map();
  const calledOn = (argument) => {
    const to = checker.getContextualType(argument);
    if (to === undefined || (to.flags & ANY) !== 0) return [];
    if (!taken.has(to)) {
      taken.set(to, (to.isUnionOrIntersection() ? to.types : [to]).filter((t) => (t.flags & ts.TypeFlags.Object) !== 0
        && t.symbol?.declarations?.some((d) => !isProjectFile(d.getSourceFile())) === true)
        .flatMap((t) => [...byName.keys()].filter((name) => name !== undefined && checker.getPropertyOfType(t, name) !== undefined).flatMap((name) => methodsOf(t, name))));
    }
    return taken.get(to);
  };
  /** `Reflect.get(x, key)` and `Object.getOwnPropertyDescriptor(x, key)`. */
  const readsByCall = (call) => ts.isPropertyAccessExpression(call.expression) && ts.isIdentifier(call.expression.expression)
    && ((call.expression.expression.text === "Reflect" && call.expression.name.text === "get")
      || (["Reflect", "Object"].includes(call.expression.expression.text) && call.expression.name.text.startsWith("getOwnPropertyDescriptor")));

  /** What `code` may run beside the units it names. */
  const unnamed = (code) => {
    const found = new Set();
    // One at a time: a long list is too much for the arguments of `push`.
    const lists = new Set();
    const add = (decls) => {
      if (lists.has(decls)) return;
      lists.add(decls);
      for (const decl of decls) found.add(decl);
    };
    const visit = (node) => {
      if (ts.isTypeNode(node)) return;
      if (ts.isIdentifier(node)) add(heldBy(node));
      if (ts.isPropertyAccessExpression(node)) add(methodsOf(checker.getTypeAtLocation(node.expression), node.name.text));
      if (ts.isElementAccessExpression(node)) {
        const type = checker.getTypeAtLocation(node.expression);
        add(methodsAt(type, node.argumentExpression));
        if (isModule(type.symbol)) add(unitsOf(type.symbol));
      }
      if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
        const [first, key] = node.arguments ?? [];
        // `await import("./commands.ts")`
        if (node.expression.kind === ts.SyntaxKind.ImportKeyword) add(unitsOf(checker.getSymbolAtLocation(first)));
        else if (first !== undefined && readsByCall(node)) {
          const type = checker.getTypeAtLocation(first);
          add(key === undefined ? methodsAtAnyKey(type) : methodsAt(type, key));
        }
        for (const argument of node.arguments ?? []) add(calledOn(argument));
      }
      // `const { now } = clock`
      if (ts.isObjectBindingPattern(node) || (ts.isObjectLiteralExpression(node) && isTakenApart(node))) {
        const type = checker.getTypeAtLocation(node);
        for (const part of node.elements ?? node.properties) {
          const name = part.propertyName ?? part.name;
          if (name !== undefined) add("text" in name ? methodsOf(type, name.text) : methodsAtAnyKey(type));
        }
      }
      ts.forEachChild(node, visit);
    };
    for (const node of code) visit(node);
    return found;
  };

  const reached = new Set();
  const pending = members.filter((decl) => !("text" in decl.name) || CALLED_BY_LANGUAGE.has(decl.name.text) || isCalledFromOutside(decl));
  const reach = (decls) => {
    for (const decl of decls) if (!reached.has(decl)) pending.push(decl);
  };
  for (const { code, calls } of topLevel) {
    reach(calls);
    reach(unnamed(code));
  }
  while (pending.length > 0) {
    const next = pending.pop();
    const decl = ts.isPropertyDeclaration(next) ? next.initializer : next;
    if (reached.has(decl) || !units.has(decl)) continue;
    reached.add(decl);
    const { facts, body } = units.get(decl);
    reach(facts.calls);
    reach(unnamed([...body, ...(decl.parameters ?? [])]));
  }
  return reached;
}
