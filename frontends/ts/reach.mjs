// Which functions the program can run (issue #263).
//
// A stop for local time or locale data counts only in code that runs, so
// every function that may run has to be found: also the methods a call
// does not name, because it goes through an interface, a parent class, a
// value or the language itself. A function counted without reason can only
// stop a conversion; one left out would let a difference pass as a note.

import ts from "typescript";

/** Methods the language calls by itself: for a text, `JSON.stringify`,
 * arithmetic and `await`. Its other ones have computed names. */
const CALLED_BY_LANGUAGE = new Set(["toString", "toLocaleString", "valueOf", "toJSON", "then"]);
const ANY = ts.TypeFlags.Any | ts.TypeFlags.Unknown;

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
  const members = [...units.keys()].filter((decl) => ts.isClassLike(decl.parent)
    && (ts.isMethodDeclaration(decl) || ts.isAccessor(decl)));

  /** The names of all members of the class `decl` is in, on its side
   * (static or not); `undefined` when the class extends something the
   * checker does not know. */
  const known = new Map();
  const siblings = (decl) => {
    if (known.has(decl)) return known.get(decl);
    const cls = decl.parent;
    const parent = cls.heritageClauses?.find((h) => h.token === ts.SyntaxKind.ExtendsKeyword)?.types[0]?.expression;
    const isStatic = (ts.getCombinedModifierFlags(decl) & ts.ModifierFlags.Static) !== 0;
    const type = isStatic ? checker.getTypeOfSymbolAtLocation(cls.symbol, cls) : checker.getDeclaredTypeOfSymbol(cls.symbol);
    const names = parent !== undefined && (checker.getTypeAtLocation(parent).flags & ANY) !== 0 ? undefined
      : new Set(checker.getPropertiesOfType(type).map((p) => p.escapedName));
    known.set(decl, names);
    return names;
  };

  /** The methods that `name` of a value of type `whole` may be. A class of
   * the program and a type of the library stand for the classes that have
   * all their members; an interface or `any` stands for every class. */
  const methodsOf = (whole, name) => {
    const named = members.filter((decl) => decl.name.text === name);
    if (named.length === 0) return [];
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
  /** The same for a key only the running program knows. */
  const methodsAtKey = (whole) => {
    const type = checker.getApparentType(checker.getNonNullableType(whole));
    if ((type.flags & ANY) !== 0) return members;
    return checker.getPropertiesOfType(type).flatMap((p) => methodsOf(type, p.name));
  };

  /** What may run later because `id` is used as a value: the constructor
   * of the class it names, or anything the module it names exports
   * (`import * as commands`). */
  const heldBy = (id) => {
    const { parent } = id;
    if (ts.isPropertyAccessExpression(parent) && parent.expression === id) return [];
    if (ts.isBinaryExpression(parent) && parent.operatorToken.kind === ts.SyntaxKind.InstanceOfKeyword) return [];
    const symbol = targetSymbol(namedSymbol(id));
    const isModule = symbol !== undefined && (symbol.flags & ts.SymbolFlags.ValueModule) !== 0;
    return (isModule ? checker.getExportsOfModule(symbol).map(targetSymbol) : [symbol]).flatMap((s) => {
      const decl = s?.valueDeclaration;
      if (decl === undefined) return [];
      if (ts.isClassDeclaration(decl)) return constructionUnit(decl) ?? [];
      return (ts.isVariableDeclaration(decl) ? decl.initializer : decl) ?? [];
    });
  };

  /** What `code` may run beside the units it names. */
  const unnamed = (code) => {
    const found = [];
    const visit = (node) => {
      if (ts.isTypeNode(node)) return;
      if (ts.isIdentifier(node)) found.push(...heldBy(node));
      if (ts.isPropertyAccessExpression(node)) found.push(...methodsOf(checker.getTypeAtLocation(node.expression), node.name.text));
      if (ts.isElementAccessExpression(node)) {
        const type = checker.getTypeAtLocation(node.expression);
        const key = node.argumentExpression;
        found.push(...(ts.isStringLiteralLike(key) ? methodsOf(type, key.text) : methodsAtKey(type)));
      }
      // `const { now } = clock`
      if (ts.isObjectBindingPattern(node) || (ts.isObjectLiteralExpression(node) && isTakenApart(node))) {
        const type = checker.getTypeAtLocation(node);
        for (const part of node.elements ?? node.properties) {
          const name = part.propertyName ?? part.name;
          if (name !== undefined) found.push(...("text" in name ? methodsOf(type, name.text) : methodsAtKey(type)));
        }
      }
      ts.forEachChild(node, visit);
    };
    for (const node of code) visit(node);
    return found;
  };

  const reached = new Set();
  const pending = members.filter((decl) => !("text" in decl.name) || CALLED_BY_LANGUAGE.has(decl.name.text));
  for (const { code, calls } of topLevel) pending.push(...calls, ...unnamed(code));
  while (pending.length > 0) {
    const decl = pending.pop();
    if (reached.has(decl) || !units.has(decl)) continue;
    reached.add(decl);
    const { facts, body } = units.get(decl);
    pending.push(...facts.calls, ...unnamed([...body, ...(decl.parameters ?? [])]));
  }
  return reached;
}
