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
 * `fn` (`.catch(fn)`, `.then(.., fn)`, `.on("error", fn)`). */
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
  /** Whether `id` stands where a test has shown that it is no error: in
   * `else` of `if (id instanceof Error)`, or after `:` of the same. */
  const isNoError = (id) => {
    const symbol = symbolOf(id);
    for (let at = id; at.parent !== undefined && !ts.isFunctionLike(at); at = at.parent) {
      const p = at.parent;
      const test = ts.isIfStatement(p) && p.elseStatement === at ? p.expression
        : ts.isConditionalExpression(p) && p.whenFalse === at ? p.condition : undefined;
      if (test === undefined) continue;
      const asked = bare(test);
      if (ts.isBinaryExpression(asked) && asked.operatorToken.kind === ts.SyntaxKind.InstanceOfKeyword && ts.isIdentifier(asked.right)
        && asked.right.text === "Error" && ts.isIdentifier(asked.left) && symbolOf(asked.left) === symbol) return true;
    }
    return false;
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
    if (ts.isBinaryExpression(e)) return EITHER.has(e.operatorToken.kind) && (isError(e.left) || isError(e.right));
    if (ts.isLiteralExpression(e) || ts.isTemplateExpression(e) || ts.isFunctionLike(e) || ts.isPrefixUnaryExpression(e)) return false;
    const type = checker.getTypeAtLocation(e);
    if ((type.flags & PLAIN) !== 0 || (ts.isIdentifier(e) && isNoError(e))) return false;
    if (isHeld(declarationOf(e)) || isReason(e, type)) return true;
    const inside = insideOf(type);
    return inside.isError || inside.properties.some((p) => held.has(p));
  };
  /** `reason` of what `Promise.allSettled` gives. */
  const isReason = (e, type) => isAccess(e) && keyOf(e) === "reason" && (type.flags & ANY) !== 0
    && declarationOf(e) !== undefined && !inProgram(declarationOf(e));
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
  const methods = new Map();
  const parametersOf = (fn) => (fn?.parameters ?? []).filter((p) => p.name.text !== "this");
  const collect = (node) => {
    if (ts.isTypeNode(node)) return;
    if (ts.isMethodDeclaration(node)) {
      if (!methods.has(node.name.text)) methods.set(node.name.text, []);
      methods.get(node.name.text).push(node);
    }
    if (ts.isCatchClause(node) && node.variableDeclaration !== undefined) held.add(node.variableDeclaration);
    if ((ts.isVariableDeclaration(node) || ts.isPropertyDeclaration(node)) && node.initializer !== undefined) given.push({ to: () => [node], value: node.initializer });
    if (ts.isForOfStatement(node) && ts.isVariableDeclarationList(node.initializer)) given.push({ to: () => [node.initializer.declarations[0]], value: node.expression });
    if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken) given.push({ to: () => [declarationOf(bare(node.left))], value: node.right });
    if (ts.isPropertyAssignment(node) || ts.isShorthandPropertyAssignment(node)) {
      given.push({ to: () => {
        const type = checker.getContextualType(node.parent);
        return [node, type && checker.getPropertyOfType(checker.getNonNullableType(type), node.name.text)?.valueDeclaration];
      }, value: valueOf(node) });
    }
    if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
      const callee = bare(node.expression);
      const key = isAccess(callee) ? keyOf(callee) : undefined;
      (node.arguments ?? []).forEach((value, i) => {
        if (isHanded(node, value)) held.add(parametersOf(functionOf(value))[0]);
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
  sources.forEach(collect);
  held.delete(undefined);
  for (let left = given, before = -1; left.length !== before;) {
    before = left.length;
    left = left.filter(({ to, value }) => {
      if (!isError(value)) return true;
      for (const decl of to()) if (decl !== undefined && inProgram(decl)) held.add(decl);
      return false;
    });
  }
  return { isError, isOneError, isHanded, isHeld };
}
