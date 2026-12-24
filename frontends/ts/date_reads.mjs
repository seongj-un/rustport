// Whether a program reads any of its `Date` values (issue #236).
//
// `new Date(year, month, ...)` needs the local time zone, which the runtime
// does not have, but a date that is only made and put away has no effect on
// what the program does. `readsDates` answers true for every use it does not
// know to leave the date alone, so a wrong answer can only stop a conversion.
//
// The answer rests on the static types. Every expression whose type mentions
// a `Date` (itself, an element, a property, a parameter or the result of a
// function, a type parameter that may stand for one) must stand in one of the
// few places of `leavesAlone`; and wherever a value goes to a place with a
// type of its own (a variable, a parameter, a return, a field), that type
// must mention the same dates (`keeps`), so that no date hides behind a type
// that does not show it (`any`, `object`, `{ name: string }`).

import ts from "typescript";

/** Array methods that hand elements to their callback, or take one, and do
 * nothing else with them. */
const ELEMENT_METHODS = new Set(["map", "forEach", "filter", "find", "some", "every", "push"]);
/** Types looked at for one answer; a program with more counts as reading. */
const MAX_TYPES = 10_000;
/** Types that stand for another one, not known here. */
const OPEN = ts.TypeFlags.TypeParameter | ts.TypeFlags.IndexedAccess | ts.TypeFlags.Conditional | ts.TypeFlags.Substitution;
const ANY = ts.TypeFlags.Any | ts.TypeFlags.Unknown;
const NOTHING = ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void | ts.TypeFlags.Never;

/** Whether the project files `sources` read a `Date` anywhere, in code that
 * runs or not. `isProjectFile` tells the project's files from the library's;
 * `fsFunctionName` names the `node:fs` function a call calls. */
export function readsDates({ checker, sources, isProjectFile, fsFunctionName }) {
  const inProject = (decl) => isProjectFile(decl?.getSourceFile());
  const typeOf = (node) => checker.getTypeAtLocation(node);
  /** The library's, also when the project adds a declaration to it. */
  const isOutside = (symbol) => symbol?.declarations?.every(inProject) !== true;
  const isDate = (type) => type.symbol?.name === "Date" && isOutside(type.symbol);
  const isList = (type) => checker.isArrayType(type) || checker.isTupleType(type);
  /** A class or an interface of the library: only its type arguments count. */
  const isLibraryType = (type) => ((type.target ?? type).objectFlags & ts.ObjectFlags.ClassOrInterface) !== 0
    && isOutside(type.symbol);
  /** The type of `this` in a class is a type parameter of its own. */
  const plain = (type) => (type.isThisType ? checker.getBaseConstraintOfType(type) ?? type : type);
  const calls = (type) => checker.getSignaturesOfType(type, ts.SignatureKind.Call);
  const constructs = (type) => checker.getSignaturesOfType(type, ts.SignatureKind.Construct);
  const typesOf = (signature) => signature.parameters.map((p) => checker.getTypeOfSymbol(p));

  const parts = (type) => {
    if (type.isUnionOrIntersection()) return type.types;
    if ((type.flags & ts.TypeFlags.Object) === 0) return [];
    if (isList(type) || isLibraryType(type)) return type.target === undefined ? [] : checker.getTypeArguments(type);
    return [
      ...checker.getPropertiesOfType(type).map((p) => checker.getTypeOfSymbol(p)),
      ...[...calls(type), ...constructs(type)].flatMap((s) => [...typesOf(s), s.getReturnType()]),
      ...checker.getIndexInfosOfType(type).map((i) => i.type),
    ];
  };
  const known = new Map();
  /** Whether `type` mentions a `Date` or an open type anywhere. */
  const mentions = (whole) => {
    if (known.has(whole)) return known.get(whole);
    const seen = new Set();
    const todo = [whole];
    while (todo.length > 0) {
      const type = plain(todo.pop());
      if (seen.has(type)) continue;
      seen.add(type);
      if (known.get(type) || isDate(type) || (type.flags & OPEN) !== 0 || seen.size > MAX_TYPES) {
        known.set(whole, true);
        return true;
      }
      todo.push(...parts(type));
    }
    for (const type of seen) known.set(type, false);
    known.set(whole, false);
    return false;
  };

  const hasRest = (signature) => signature.parameters.some((p) => p.valueDeclaration?.dotDotDotToken !== undefined);
  /** `(x): x is Named`: its caller takes the type for true. */
  const saysWhatIs = (signature) => signature.declaration?.type !== undefined && ts.isTypePredicateNode(signature.declaration.type);
  /** Whether a function of the type `from` may stand where `to` is called:
   * the arguments go to `from`'s parameters, the result to `to`'s. */
  const keepsCall = (from, to, busy) => {
    if (from.length !== 1 || to.length !== 1) return false;
    const [f, t] = [from[0], to[0]];
    if ([f, t].some((s) => s.typeParameters !== undefined || hasRest(s) || saysWhatIs(s))) return false;
    const given = typesOf(t);
    const result = t.getReturnType();
    if ((result.flags & ts.TypeFlags.Void) !== 0 ? mentions(f.getReturnType()) : !keeps(f.getReturnType(), result, busy)) return false;
    return typesOf(f).every((type, i) => i >= given.length || keeps(given[i], type, busy));
  };
  /** `keeps` for a part of a value two names may change: what is put in
   * through one of them shows in the other's type. */
  const same = (a, b, busy) => (calls(a).length > 0 && calls(b).length > 0) || mentions(a) === mentions(b) ? keeps(a, b, busy) : false;
  /** Whether a value of the type `from` in a place of the type `to` still
   * shows every `Date` it mentions, and `to` names none it hides. */
  function keeps(from, to, busy = new Set()) {
    const [a, b] = [plain(from), plain(to)];
    if (a === b) return true;
    if (!mentions(a) && !mentions(b)) return true;
    if (((a.flags | b.flags) & (ANY | OPEN)) !== 0) return false;
    if ((a.flags & NOTHING) !== 0) return true;
    if (a.isUnion()) return a.types.every((type) => keeps(type, b, busy));
    if (b.isUnion()) return b.types.some((type) => keeps(a, type, new Set(busy)));
    if (isDate(a) || isDate(b)) return isDate(a) && isDate(b);
    if ((a.flags & b.flags & ts.TypeFlags.Object) === 0) return false;
    // Types that hold themselves: a pair already being compared holds
    // unless something else in it does not.
    const pair = `${a.id}:${b.id}`;
    if (busy.has(pair)) return true;
    busy.add(pair);
    if (isList(a) || isList(b)) {
      if (!isList(a) || !isList(b)) return false;
      const [xs, ys] = [checker.getTypeArguments(a), checker.getTypeArguments(b)];
      const fixed = (type) => !checker.isTupleType(type) || type.target.elementFlags.every((f) => f === ts.ElementFlags.Required);
      if (!fixed(a) || !fixed(b)) return false;
      if (checker.isTupleType(b)) return checker.isTupleType(a) && xs.length === ys.length && xs.every((x, i) => same(x, ys[i], busy));
      return xs.every((x) => same(x, ys[0], busy));
    }
    if (isLibraryType(a) || isLibraryType(b)) return false;
    if (constructs(a).length > 0 || constructs(b).length > 0) return false;
    if ([a, b].some((type) => checker.getIndexInfosOfType(type).length > 0)) return false;
    if ((calls(a).length > 0 || calls(b).length > 0) && !keepsCall(calls(a), calls(b), busy)) return false;
    const properties = (type) => new Map(checker.getPropertiesOfType(type).map((p) => [p.escapedName, checker.getTypeOfSymbol(p)]));
    const [ps, qs] = [properties(a), properties(b)];
    return [...new Set([...ps.keys(), ...qs.keys()])].every((name) => {
      const [p, q] = [ps.get(name), qs.get(name)];
      return p !== undefined && q !== undefined ? same(p, q, busy) : !mentions(p ?? q);
    });
  }

  const inner = (e) => {
    while (ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e)) e = e.expression;
    return e;
  };
  /** What a value without a type is known to be, for `node:fs` has none
   * here: the text of a file, or an array made from it. */
  const madeOfText = (node) => {
    const e = inner(node);
    if (!ts.isCallExpression(e) || (typeOf(e).flags & ts.TypeFlags.Any) === 0) return undefined;
    if (fsFunctionName(e) === "readFileSync") return "text";
    if (!ts.isPropertyAccessExpression(e.expression)) return undefined;
    const name = e.expression.name.text;
    const whole = madeOfText(e.expression.expression);
    if (whole === "text" && (name === "toString" || name === "trim")) return "text";
    if (whole === "text" && name === "split") return "array";
    return whole === "array" && (name === "map" || name === "filter") && e.arguments.length === 1 ? "array" : undefined;
  };
  /** The elements of `readFileSync(..).split(..).map(callback)`. */
  const mapped = (node) => {
    const e = inner(node);
    if (madeOfText(e) !== "array" || e.expression.name.text !== "map") return undefined;
    const [callback, ...others] = calls(typeOf(e.arguments[0]));
    return callback === undefined || others.length > 0 || callback.typeParameters !== undefined || typesOf(callback).some(mentions)
      ? undefined : callback.getReturnType();
  };

  /** Whether the value of `e` may go to a place of the type `to`. */
  const goes = (e, to) => {
    const from = inner(e);
    if (ts.isArrayLiteralExpression(from) && from.elements.length === 0) return true;
    const element = mapped(from);
    if (element !== undefined && mentions(element)) return checker.isArrayType(to) && same(element, checker.getTypeArguments(to)[0], new Set());
    return keeps(typeOf(from), to);
  };
  /** The type a `return` of the function around `node` goes to. */
  const returned = (node) => {
    const fn = ts.findAncestor(node.parent, ts.isFunctionLike);
    const plainCall = fn !== undefined && fn.asteriskToken === undefined && (ts.getCombinedModifierFlags(fn) & ts.ModifierFlags.Async) === 0;
    return plainCall ? checker.getSignatureFromDeclaration(fn)?.getReturnType() : undefined;
  };
  const isElementMethod = (callee) => ts.isPropertyAccessExpression(callee) && ELEMENT_METHODS.has(callee.name.text)
    && isList(checker.getNonNullableType(typeOf(callee.expression)));
  /** A call that runs the project's own code, or an array method above. */
  const isKnownCall = (call) => {
    const signature = checker.getResolvedSignature(call);
    if (ts.isNewExpression(call) && signature !== undefined && signature.declaration === undefined) {
      // A class with no constructor of its own.
      return isProjectMember(typeOf(call.expression).symbol);
    }
    if (!inProject(signature?.declaration)) return isElementMethod(call.expression);
    return !saysWhatIs(signature);
  };
  const argumentGoes = (call, argument) => {
    const to = ts.isSpreadElement(argument) ? undefined : checker.getContextualType(argument);
    return to !== undefined && isKnownCall(call) && goes(argument, to);
  };
  const isProjectMember = (symbol) => symbol?.declarations?.length > 0 && symbol.declarations.every(inProject);
  /** The type of a pattern may be taken apart by it. */
  const comesApart = (pattern) => {
    const type = typeOf(pattern);
    if (pattern.elements.some((e) => ts.isBindingElement(e) && e.dotDotDotToken !== undefined)) return false;
    if (ts.isArrayBindingPattern(pattern)) return isList(type);
    return !type.isUnion() && pattern.elements.every((e) => {
      const name = e.propertyName ?? e.name;
      return ts.isIdentifier(name) && isProjectMember(checker.getPropertyOfType(type, name.text));
    });
  };

  /** Whether the place of the expression `e`, whose type mentions a `Date`,
   * leaves the date alone. Where the value goes is checked in `goesWrong`. */
  const leavesAlone = (e) => {
    const p = e.parent;
    if (ts.isParenthesizedExpression(p) || ts.isNonNullExpression(p) || ts.isExpressionStatement(p) || ts.isExportAssignment(p)) return true;
    if (ts.isAsExpression(p) || ts.isTypeAssertionExpression(p) || ts.isSatisfiesExpression(p)) return true;
    if (ts.isVariableDeclaration(p) || ts.isPropertyDeclaration(p) || ts.isParameter(p) || ts.isBindingElement(p)) return p.initializer === e;
    if (ts.isReturnStatement(p) || (ts.isArrowFunction(p) && p.body === e)) return true;
    if (ts.isBinaryExpression(p)) {
      return p.operatorToken.kind === ts.SyntaxKind.EqualsToken && !ts.isArrayLiteralExpression(p.left) && !ts.isObjectLiteralExpression(p.left);
    }
    if (ts.isConditionalExpression(p)) return p.condition !== e;
    if (ts.isArrayLiteralExpression(p) || ts.isPropertyAssignment(p) || ts.isShorthandPropertyAssignment(p)) return true;
    if (ts.isForOfStatement(p)) {
      return p.expression === e && p.awaitModifier === undefined && ts.isVariableDeclarationList(p.initializer) && isList(typeOf(e));
    }
    if (ts.isCallExpression(p) || ts.isNewExpression(p)) {
      return p.expression === e ? isKnownCall(p) : argumentGoes(p, e) || mapped(p) !== undefined;
    }
    if (ts.isElementAccessExpression(p)) {
      return p.expression === e && isList(checker.getNonNullableType(typeOf(e))) && (typeOf(p.argumentExpression).flags & ts.TypeFlags.NumberLike) !== 0;
    }
    if (ts.isPropertyAccessExpression(p)) {
      if (isList(checker.getNonNullableType(typeOf(e)))) {
        return p.name.text === "length" || (ts.isCallExpression(p.parent) && p.parent.expression === p && isElementMethod(p));
      }
      return isProjectMember(checker.getSymbolAtLocation(p.name));
    }
    return ts.isExpressionWithTypeArguments(p) && inProject(checker.getTypeAtLocation(p).symbol?.declarations?.[0]);
  };

  /** Whether `node` hands a value to a place whose type hides a `Date`. */
  const goesWrong = (node) => {
    if (ts.isVariableDeclaration(node) || ts.isPropertyDeclaration(node) || ts.isParameter(node) || ts.isBindingElement(node)) {
      return node.initializer !== undefined && !goes(node.initializer, typeOf(node.name));
    }
    if (ts.isAsExpression(node) || ts.isTypeAssertionExpression(node) || ts.isSatisfiesExpression(node)) {
      return !goes(node.expression, checker.getTypeFromTypeNode(node.type));
    }
    if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken) return !goes(node.right, typeOf(node.left));
    if (ts.isReturnStatement(node) || ts.isArrowFunction(node)) {
      const value = ts.isReturnStatement(node) ? node.expression : ts.isBlock(node.body) ? undefined : node.body;
      if (value === undefined) return false;
      const to = returned(value);
      return to === undefined ? mentions(typeOf(value)) : !goes(value, to);
    }
    // `[row, named]` and `c ? row : named` have the wider type of the two.
    if (ts.isConditionalExpression(node)) return [node.whenTrue, node.whenFalse].some((e) => !goes(e, typeOf(node)));
    if (ts.isArrayLiteralExpression(node)) {
      const type = typeOf(node);
      const elements = isList(type) ? checker.getTypeArguments(type) : [];
      return node.elements.some((e, i) => mentions(typeOf(e)) && !goes(e, elements[checker.isTupleType(type) ? i : 0] ?? type));
    }
    if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
      // `leavesAlone` has the arguments that mention a date; a callback
      // that does not say so may still be handed one.
      return (node.arguments ?? []).some((argument) => {
        const to = ts.isSpreadElement(argument) ? undefined : checker.getContextualType(argument);
        return to !== undefined && mentions(to) && !argumentGoes(node, argument);
      });
    }
    if (ts.isClassLike(node)) {
      const type = typeOf(node);
      return type.isClassOrInterface() && checker.getBaseTypes(type).some((base) => isDate(base) || !keeps(type, base));
    }
    return ts.isObjectBindingPattern(node) || ts.isArrayBindingPattern(node) ? mentions(typeOf(node)) && !comesApart(node) : false;
  };

  /** Names that are not the value of anything: declared, of a member, of an
   * import. The members' values are the expressions around them. */
  const isOnlyName = (node) => {
    const p = node.parent;
    return ts.isIdentifier(node) && ((p.name === node && !ts.isShorthandPropertyAssignment(p)) || p.propertyName === node
      || p.label === node || ts.isImportSpecifier(p) || ts.isExportSpecifier(p) || ts.isImportClause(p));
  };
  /** The type of the variable or the member `e` names, whatever the checker
   * narrows it to here: it does not see that a callback has put a date into
   * a variable that was `null`. */
  const declaredType = (e) => {
    if (ts.isElementAccessExpression(e)) {
      const list = checker.getNonNullableType(typeOf(e.expression));
      const at = typeOf(e.argumentExpression);
      if (checker.isArrayType(list)) return checker.getTypeArguments(list)[0];
      return checker.isTupleType(list) && at.isNumberLiteral() ? checker.getTypeArguments(list)[at.value] : list;
    }
    if (!ts.isIdentifier(e) && !ts.isPropertyAccessExpression(e)) return undefined;
    let symbol = ts.isShorthandPropertyAssignment(e.parent)
      ? checker.getShorthandAssignmentValueSymbol(e.parent) : checker.getSymbolAtLocation(ts.isIdentifier(e) ? e : e.name);
    if (symbol !== undefined && (symbol.flags & ts.SymbolFlags.Alias) !== 0) symbol = checker.getAliasedSymbol(symbol);
    return symbol && checker.getTypeOfSymbol(symbol);
  };
  const isAbstract = (node) => (ts.getCombinedModifierFlags(node) & ts.ModifierFlags.Abstract) !== 0;
  const reads = (node) => {
    if (ts.isExpressionWithTypeArguments(node)) {
      // `implements` and an interface's `extends` name types only.
      return node.parent.token === ts.SyntaxKind.ExtendsKeyword && ts.isClassLike(node.parent.parent) && reads(node.expression);
    }
    if (ts.isTypeNode(node) || ts.isInterfaceDeclaration(node) || ts.isTypeAliasDeclaration(node) || isOnlyName(node)) return false;
    // Values from outside the project, and the ways around the types.
    if (ts.isDecorator(node) || (ts.canHaveModifiers(node) && ts.getModifiers(node)?.some((m) => m.kind === ts.SyntaxKind.DeclareKeyword))) return true;
    // An overload shows its callers other types than the body has.
    if (ts.isFunctionLike(node) && node.body === undefined && !ts.isTypeElement(node) && !isAbstract(node)) return true;
    if (ts.isIdentifier(node) && (node.text === "arguments" || node.text === "eval")) return true;
    if (ts.isExpression(node)) {
      const type = typeOf(node);
      if (node.kind === ts.SyntaxKind.ThisKeyword && (type.flags & ANY) !== 0) return true;
      const declared = declaredType(node);
      if (declared !== undefined && declared !== type && (mentions(declared) || mentions(type))) return true;
      const made = mapped(node);
      if ((mentions(type) || (made !== undefined && mentions(made))) && !leavesAlone(node)) return true;
    }
    return goesWrong(node) || ts.forEachChild(node, reads) === true;
  };
  return sources.some((source) => ts.forEachChild(source, reads) === true);
}
