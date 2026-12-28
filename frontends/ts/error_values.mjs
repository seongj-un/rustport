// Which values hold an error (issue #267): printing one whole writes its
// stack, which names files and lines of the original.
//
// The type says it for `Error` and for what has one inside. A caught error
// has the type `unknown` or `any`, so it is followed into the parameters,
// variables and properties it is given to.

import ts from "typescript";

import { bare, isAccess, keyOf } from "./syntax.mjs";

const ANY = ts.TypeFlags.Any | ts.TypeFlags.Unknown;
const PLAIN = ts.TypeFlags.StringLike | ts.TypeFlags.NumberLike | ts.TypeFlags.BigIntLike | ts.TypeFlags.BooleanLike
  | ts.TypeFlags.ESSymbolLike | ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void | ts.TypeFlags.Never;
/** How far into a type an error is looked for; `console.log` shows less. */
const MAX_INSIDE = 4;
const ADDS = new Set(["push", "unshift", "add", "set"]);
const EITHER = new Set([ts.SyntaxKind.BarBarToken, ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.AmpersandAmpersandToken]);

/** `isError(e)`: `e` is an error or has one inside. `isOneError(e)`: it is
 * one itself. `isHanded(call, fn)`: `call` gives an error to its argument
 * `fn` (`.catch(fn)`, `.then(.., fn)`, `.on("error", fn)`).
 * `isMessageFirst(e)`: `e` is `error.message || error`, which is the error
 * only where the message is empty. `isOnlyError(decl)`: what the variable or
 * parameter holds is an error or no object at all. `follow()`: finds the
 * names an error is given to, and comes before all of these but `isHanded`. */
export function errorValues({ checker, sources, inProgram, symbolOf }) {
  const isErrorType = (type) => {
    const stack = (type.flags & ts.TypeFlags.Object) !== 0 ? checker.getPropertyOfType(type, "stack") : undefined;
    return stack !== undefined && !stack.declarations?.some(inProgram);
  };
  /** Whether a value of the type has an error inside by its type, and the
   * declarations of the properties it has inside. */
  const insides = new Map();
  const insideOf = (whole) => {
    if (!insides.has(whole)) {
      const found = { isError: false, properties: [] };
      const seen = new Set();
      const visit = (type, depth) => {
        if (depth > MAX_INSIDE || seen.has(type) || (type.flags & (ANY | PLAIN)) !== 0) return;
        seen.add(type);
        if (type.isUnionOrIntersection()) type.types.forEach((t) => visit(t, depth));
        else if (isErrorType(type)) found.isError = true;
        else if ((type.flags & ts.TypeFlags.Object) === 0 || type.getCallSignatures().length > 0) return;
        else if (type.symbol?.declarations?.some(inProgram) || type.symbol === undefined) {
          for (const p of checker.getPropertiesOfType(type)) {
            if (p.valueDeclaration !== undefined) found.properties.push(p.valueDeclaration);
            visit(checker.getTypeOfSymbol(p), depth + 1);
          }
        }
        if ((type.objectFlags & ts.ObjectFlags.Reference) !== 0) checker.getTypeArguments(type).forEach((t) => visit(t, depth + 1));
      };
      visit(whole, 0);
      insides.set(whole, found);
    }
    return insides.get(whole);
  };

  /** What `e` reads: a variable, a parameter, a property. */
  const declarationOf = (e) => {
    if (ts.isIdentifier(e)) return symbolOf(e)?.valueDeclaration;
    const key = isAccess(e) ? keyOf(e) : undefined;
    return key === undefined ? undefined : checker.getPropertyOfType(checker.getTypeAtLocation(e.expression), key)?.valueDeclaration;
  };
  /** The parameter the type of an unnamed function names in the place of
   * `decl` (`onError: (e: unknown) => void` for `(e) => ..`). */
  const askedFor = (decl) => {
    const fn = decl.parent;
    if (!ts.isParameter(decl) || !(ts.isArrowFunction(fn) || ts.isFunctionExpression(fn))) return undefined;
    return checker.getContextualType(fn)?.getCallSignatures()[0]?.declaration?.parameters[fn.parameters.indexOf(decl)];
  };
  /** Whether `test` being `truth` shows that `symbol` is no error:
   * `x instanceof Error` that is false, `!(x instanceof Error)` that is true. */
  const rulesOut = (test, truth, symbol) => {
    const asked = bare(test);
    if (ts.isPrefixUnaryExpression(asked) && asked.operator === ts.SyntaxKind.ExclamationToken) return rulesOut(asked.operand, !truth, symbol);
    return !truth && ts.isBinaryExpression(asked) && asked.operatorToken.kind === ts.SyntaxKind.InstanceOfKeyword && ts.isIdentifier(asked.right)
      && asked.right.text === "Error" && ts.isIdentifier(asked.left) && symbolOf(asked.left) === symbol;
  };
  /** Whether what stands below `statement` does not run after it. */
  const leaves = (statement) => {
    if (ts.isBlock(statement)) return statement.statements.some(leaves);
    return ts.isReturnStatement(statement) || ts.isThrowStatement(statement) || ts.isBreakOrContinueStatement(statement)
      // `process.exit(1)`
      || (ts.isExpressionStatement(statement) && (checker.getTypeAtLocation(statement.expression).flags & ts.TypeFlags.Never) !== 0);
  };
  const isSetIn = (node, symbol) => (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken
    && ts.isIdentifier(bare(node.left)) && symbolOf(bare(node.left)) === symbol) || ts.forEachChild(node, (child) => isSetIn(child, symbol)) === true;
  /** Whether `id` stands where a test has shown that it is no error: in
   * `else` of `if (id instanceof Error)`, after `:` of the same, or below
   * one whose code leaves. */
  const isNoError = (id) => {
    const symbol = symbolOf(id);
    for (let at = id; at.parent !== undefined && !ts.isFunctionLike(at); at = at.parent) {
      const p = at.parent;
      if ((ts.isIfStatement(p) && p.expression !== at && rulesOut(p.expression, p.thenStatement === at, symbol))
        || (ts.isConditionalExpression(p) && p.condition !== at && rulesOut(p.condition, p.whenTrue === at, symbol))) return !isSetIn(at, symbol);
      for (let i = (p.statements?.indexOf(at) ?? 0) - 1; i >= 0; i--) {
        const above = p.statements[i];
        if (ts.isIfStatement(above) && rulesOut(above.expression, false, symbol) && leaves(above.thenStatement)) {
          return !p.statements.slice(i + 1, p.statements.indexOf(at) + 1).some((s) => isSetIn(s, symbol));
        }
      }
    }
    return false;
  };
  /** Whether `a` and `b` are the same name, or the same property of one. */
  const isSame = (a, b) => {
    [a, b] = [bare(a), bare(b)];
    if (ts.isIdentifier(a)) return ts.isIdentifier(b) && symbolOf(a) !== undefined && symbolOf(a) === symbolOf(b);
    if (a.kind === ts.SyntaxKind.ThisKeyword) return b.kind === a.kind;
    return isAccess(a) && isAccess(b) && keyOf(a) !== undefined && keyOf(a) === keyOf(b) && isSame(a.expression, b.expression);
  };
  const isMessageFirst = (e) => {
    if (!ts.isBinaryExpression(e) || (e.operatorToken.kind !== ts.SyntaxKind.BarBarToken && e.operatorToken.kind !== ts.SyntaxKind.QuestionQuestionToken)) return false;
    const message = bare(e.left);
    if (!isAccess(message) || keyOf(message) !== "message" || !isSame(message.expression, e.right)) return false;
    // Not an object of the program that has an error beside a message.
    const type = checker.getTypeAtLocation(e.right);
    return (type.isUnion() ? type.types : [type]).every((t) => (t.flags & (ANY | PLAIN)) !== 0 || isErrorType(t));
  };

  /** Parameters, variables and properties an error was given to. */
  const held = new Set();
  const isHeld = (decl) => decl !== undefined && (held.has(decl) || held.has(askedFor(decl)));
  const valueOf = (property) => (ts.isPropertyAssignment(property) ? property.initializer
    : ts.isShorthandPropertyAssignment(property) ? property.name : ts.isSpreadAssignment(property) ? property.expression : undefined);
  const isError = (e) => {
    e = bare(e);
    // The checker is slow on literals inside literals: look at the parts.
    if (ts.isObjectLiteralExpression(e)) return e.properties.some((p) => valueOf(p) !== undefined && isError(valueOf(p)));
    if (ts.isArrayLiteralExpression(e)) return e.elements.some(isError);
    if (ts.isSpreadElement(e)) return isError(e.expression);
    if (ts.isConditionalExpression(e)) return isError(e.whenTrue) || isError(e.whenFalse);
    if (ts.isBinaryExpression(e)) return EITHER.has(e.operatorToken.kind) && !isMessageFirst(e) && (isError(e.left) || isError(e.right));
    if (ts.isLiteralExpression(e) || ts.isTemplateExpression(e) || ts.isFunctionLike(e) || ts.isPrefixUnaryExpression(e)) return false;
    const type = checker.getTypeAtLocation(e);
    if ((type.flags & PLAIN) !== 0 || (ts.isIdentifier(e) && isNoError(e))) return false;
    if (isHeld(declarationOf(e)) || isReason(e, type)) return true;
    const inside = insideOf(type);
    return inside.isError || inside.properties.some((p) => held.has(p));
  };
  /** `reason` of what `Promise.allSettled` gives, `cause` of an error. */
  const isReason = (e, type) => {
    const key = isAccess(e) && (type.flags & ANY) !== 0 ? keyOf(e) : undefined;
    if (key !== "reason" && key !== "cause") return false;
    const decl = declarationOf(e);
    return decl !== undefined ? !inProgram(decl) : key === "cause" && isOneError(e.expression);
  };
  const isOneError = (e) => {
    const type = checker.getTypeAtLocation(e);
    if ((type.flags & ANY) !== 0) return isError(e);
    return (type.isUnion() ? type.types : [type]).some(isErrorType);
  };
  const isHanded = (call, fn) => {
    const callee = ts.isCallExpression(call) ? bare(call.expression) : undefined;
    if (callee === undefined || !isAccess(callee)) return false;
    const key = keyOf(callee);
    const [first, second] = call.arguments;
    return key === "catch" ? first === fn : second === fn
      && (key === "then" || (["on", "once"].includes(key) && ts.isStringLiteralLike(first) && /error|exception|rejection/i.test(first.text)));
  };

  /** The function `e` is or names. */
  const functionOf = (e) => {
    e = bare(e);
    if (ts.isFunctionLike(e)) return e;
    const decl = declarationOf(e);
    if (decl === undefined || ts.isFunctionLike(decl)) return decl;
    const value = ts.isVariableDeclaration(decl) || ts.isPropertyDeclaration(decl) ? decl.initializer && bare(decl.initializer) : undefined;
    return value !== undefined && ts.isFunctionLike(value) ? value : undefined;
  };
  /** Every place where a value is given to a name: `{ to, value }`. */
  const given = [];
  const caught = []; // the names of what is thrown
  const thrown = []; // the values
  const passed = []; // parameters of functions that are given to something
  const methods = new Map();
  const parametersOf = (fn) => (fn?.parameters ?? []).filter((p) => p.name.text !== "this");
  const collect = (node) => {
    if (ts.isTypeNode(node)) return;
    if (ts.isMethodDeclaration(node)) {
      if (!methods.has(node.name.text)) methods.set(node.name.text, []);
      methods.get(node.name.text).push(node);
    }
    if (ts.isCatchClause(node) && node.variableDeclaration !== undefined) caught.push(node.variableDeclaration);
    if (ts.isThrowStatement(node)) thrown.push(node.expression);
    if (ts.isIdentifier(node) && node.parent.name !== node && node.parent.expression !== node && !isHanded(node.parent, node)
      && !ts.isExportSpecifier(node.parent) && !ts.isImportSpecifier(node.parent)) {
      let symbol = symbolOf(node);
      if (symbol !== undefined && (symbol.flags & ts.SymbolFlags.Alias) !== 0) symbol = checker.getAliasedSymbol(symbol);
      const decl = symbol?.valueDeclaration;
      const value = decl !== undefined && ts.isVariableDeclaration(decl) && decl.initializer !== undefined ? bare(decl.initializer) : decl;
      if (value !== undefined && ts.isFunctionLike(value)) passed.push(...parametersOf(value));
    }
    if ((ts.isVariableDeclaration(node) || ts.isPropertyDeclaration(node)) && node.initializer !== undefined) given.push({ to: () => [node], value: node.initializer });
    if (ts.isForOfStatement(node) && ts.isVariableDeclarationList(node.initializer)) given.push({ to: () => [node.initializer.declarations[0]], value: node.expression });
    if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken) given.push({ to: () => [declarationOf(bare(node.left))], value: node.right });
    if (ts.isPropertyAssignment(node) || ts.isShorthandPropertyAssignment(node)) {
      given.push({ to: () => {
        const type = checker.getContextualType(node.parent);
        // `{ [key]: error }` has no name, `{ ["cause"]: error }` has one.
        const name = ts.isComputedPropertyName(node.name) ? node.name.expression : node.name;
        const key = name === node.name || ts.isStringLiteralLike(name) ? name.text : undefined;
        return [node, key !== undefined && type ? checker.getPropertyOfType(checker.getNonNullableType(type), key)?.valueDeclaration : undefined];
      }, value: valueOf(node) });
    }
    if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
      const callee = bare(node.expression);
      const key = isAccess(callee) ? keyOf(callee) : undefined;
      if ((key ?? callee.text) === "reject") thrown.push(...(node.arguments ?? []));
      (node.arguments ?? []).forEach((value, i) => {
        if (isHanded(node, value)) caught.push(parametersOf(functionOf(value))[0]);
        given.push({ to: () => {
          // A method may be another one of the same name: the call names
          // the one of an interface.
          const functions = [checker.getResolvedSignature(node)?.declaration, ...((key !== undefined && methods.get(key)) || [])];
          const at = functions.map(parametersOf).map((all) => all[i] ?? (all.at(-1)?.dotDotDotToken && all.at(-1)));
          return ADDS.has(key) ? [...at, declarationOf(bare(callee.expression))] : at;
        }, value });
      });
    }
    ts.forEachChild(node, collect);
  };

  /** Those of `held` that get another object too. */
  const mixed = new Set();
  const isOther = (e) => {
    e = bare(e);
    if (ts.isSpreadElement(e)) return isOther(e.expression);
    if (ts.isArrayLiteralExpression(e)) return e.elements.some(isOther);
    if (ts.isConditionalExpression(e)) return isOther(e.whenTrue) || isOther(e.whenFalse);
    if (ts.isBinaryExpression(e) && EITHER.has(e.operatorToken.kind)) return isOther(e.left) || isOther(e.right);
    const decl = declarationOf(e);
    if (isHeld(decl)) return mixed.has(decl) || mixed.has(askedFor(decl));
    const type = checker.getTypeAtLocation(e);
    return !(type.isUnion() ? type.types : [type]).every((t) => (t.flags & PLAIN) !== 0 || isErrorType(t));
  };
  const follow = () => {
    sources.forEach(collect);
    for (const decl of caught) if (decl !== undefined) held.add(decl);
    for (let left = given, before = -1; left.length !== before;) {
      before = left.length;
      left = left.filter(({ to, value }) => {
        if (!isError(value)) return true;
        for (const decl of to()) if (decl !== undefined && inProgram(decl)) held.add(decl);
        return false;
      });
    }
    passed.forEach((decl) => mixed.add(decl));
    for (let before = -1; mixed.size !== before;) {
      before = mixed.size;
      if (thrown.some(isOther)) caught.forEach((decl) => mixed.add(decl));
      for (const { to, value } of given) for (const decl of to()) if (held.has(decl) && isOther(value)) mixed.add(decl);
    }
  };
  const isOnlyError = (decl) => isHeld(decl) && !mixed.has(decl) && !mixed.has(askedFor(decl));
  return { follow, isError, isOneError, isHanded, isHeld, isOnlyError, isMessageFirst };
}
