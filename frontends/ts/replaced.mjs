// Built-in functions that the program replaces or adds (issue #229):
// `String.prototype.trim = ..`, `Date.parse = ..`, `Object.defineProperty(
// Array.prototype, "last", ..)`. Every other rule takes `x.trim()` for the
// function of the language, and so does the converted program.

import ts from "typescript";

import { libraryCalls } from "./library_calls.mjs";
import { bare, isAccess, keyOf, shortened, wrapped } from "./syntax.mjs";

/** Functions that write members of their first argument. */
const WRITERS = new Set([
  "Object.assign", "Object.defineProperties", "Object.defineProperty", "Object.setPrototypeOf",
  "Reflect.defineProperty", "Reflect.deleteProperty", "Reflect.set", "Reflect.setPrototypeOf",
]);
const DEFINERS = new Set(["__defineGetter__", "__defineSetter__"]);
/** What a file gives to others the old way (`module.exports = ..`). */
const EXPORTS = new Set(["exports", "module"]);
/** Members that are there to be set, and are no functions. The types here do
 * not declare them all. */
const SETTINGS = new Set(["Error.stackTraceLimit", "process.exitCode", "process.noDeprecation", "process.title"]);
/** How many names set to one another are followed. */
const MAX_NAMES = 8;

/** Whether `node` is written to: assigned, counted up, deleted, or a name in
 * a pattern that is assigned (`[a.b] = pair`). */
function isWritten(node) {
  let e = wrapped(node);
  let { parent } = e;
  if (ts.isDeleteExpression(parent)) return true;
  if (ts.isPrefixUnaryExpression(parent) || ts.isPostfixUnaryExpression(parent)) {
    return parent.operator === ts.SyntaxKind.PlusPlusToken || parent.operator === ts.SyntaxKind.MinusMinusToken;
  }
  while (ts.isArrayLiteralExpression(parent) || ts.isObjectLiteralExpression(parent) || ts.isSpreadElement(parent)
    || ts.isSpreadAssignment(parent) || (ts.isPropertyAssignment(parent) && parent.initializer === e)) [e, parent] = [parent, parent.parent];
  const isAssigned = ts.isBinaryExpression(parent) && parent.left === e
    && parent.operatorToken.kind >= ts.SyntaxKind.FirstAssignment && parent.operatorToken.kind <= ts.SyntaxKind.LastAssignment;
  return isAssigned || (ts.isForOfStatement(parent) && parent.initializer === e);
}

const TAKES_MISSING = new Set([ts.SyntaxKind.QuestionQuestionEqualsToken, ts.SyntaxKind.BarBarEqualsToken]);
/** Whether writing to `node` leaves the function that is there: it is only
 * set where there is none (`Array.prototype.at ??= ..`, `if
 * (!Array.prototype.at) ..`), or bound to its object (`this.get =
 * this.get.bind(this)`). */
function keepsFunction(node) {
  const e = wrapped(node);
  const { parent } = e;
  if (!ts.isBinaryExpression(parent) || parent.left !== e) return false;
  if (TAKES_MISSING.has(parent.operatorToken.kind)) return true;
  if (parent.operatorToken.kind !== ts.SyntaxKind.EqualsToken) return false;
  const isSame = (other) => isAccess(other) && other.getText() === node.getText();
  const value = bare(parent.right);
  if (ts.isCallExpression(value) && isAccess(value.expression) && keyOf(value.expression) === "bind" && isSame(bare(value.expression.expression))) return true;
  const guard = ts.findAncestor(parent, (n) => n.parent !== undefined && ts.isIfStatement(n.parent) && n.parent.thenStatement === n)?.parent;
  const asked = guard && bare(guard.expression);
  return asked !== undefined && ts.isPrefixUnaryExpression(asked) && asked.operator === ts.SyntaxKind.ExclamationToken && isSame(bare(asked.operand));
}

/** `(node) => name`: what the expression `node` replaces, `undefined` when
 * nothing. Setting what is no function (`process.exitCode`, `regex.lastIndex`,
 * `error.message`) replaces nothing. `objectOf` names the module of Node or
 * the global object that an expression is. */
export function replacedFunctions({ checker, isProjectFile, symbolOf, isGlobal, objectOf }) {
  const isHere = (d) => isProjectFile(d.getSourceFile());
  const libraryCall = libraryCalls(checker, isProjectFile);
  const typeAt = (e) => checker.getTypeAtLocation(e);
  /** The value a `const` stands for, else `e` itself. */
  const valueOf = (e, names = 0) => {
    e = bare(e);
    const decl = ts.isIdentifier(e) && names < MAX_NAMES ? symbolOf(e)?.valueDeclaration : undefined;
    const isConst = decl !== undefined && isHere(decl) && ts.isVariableDeclaration(decl) && decl.initializer !== undefined
      && (ts.getCombinedNodeFlags(decl) & ts.NodeFlags.Const) !== 0;
    return isConst ? valueOf(decl.initializer, names + 1) : e;
  };
  /** Whether `e` is what the instances of a class take their methods from. */
  const isPrototype = (e) => {
    if (ts.isCallExpression(e)) return isAccess(e.expression) && keyOf(e.expression) === "getPrototypeOf" && isGlobal(bare(e.expression.expression), "Object");
    if (!isAccess(e)) return false;
    // A field that a type of the program calls `prototype` is not one.
    const own = checker.getPropertyOfType(typeAt(bare(e.expression)), "prototype");
    const isField = own?.declarations?.some((d) => isHere(d) && (ts.isClassElement(d) || ts.isTypeElement(d) || ts.isObjectLiteralElementLike(d)));
    return keyOf(e) === "__proto__" || (keyOf(e) === "prototype" && !isField);
  };
  /** Whether `e` is an object of the language or of Node that every file
   * sees: `Math`, `globalThis.Date`, `process.stdout`. */
  const isBuiltIn = (e) => {
    if (objectOf(e) !== undefined) return true;
    if (isAccess(e)) {
      const owner = objectOf(e.expression);
      return owner === "globalThis" || (owner === "process" && /^std(out|err)$/.test(keyOf(e) ?? ""));
    }
    if (!ts.isIdentifier(e) || EXPORTS.has(e.text)) return false;
    const { declarations = [], flags = 0 } = symbolOf(e) ?? {};
    return declarations.length > 0 && (flags & ts.SymbolFlags.Value) !== 0 && isGlobal(e, e.text) && declarations.some((d) => !isHere(d));
  };
  /** The member `key` of `owner`, where the language or Node declares it. */
  const declared = (owner, key) => {
    const member = key === undefined ? undefined : checker.getPropertyOfType(checker.getApparentType(typeAt(owner)), key);
    return member?.declarations?.length > 0 && !member.declarations.some(isHere) ? member : undefined;
  };
  const isFunction = (member) => (member.flags & (ts.SymbolFlags.Method | ts.SymbolFlags.Function)) !== 0;
  const nameOf = (e) => {
    const key = isAccess(e) ? keyOf(e) : undefined; // JSON escapes half a character, which the IR may not have
    if (isAccess(e)) return `${nameOf(bare(e.expression))}${ts.isPropertyAccessExpression(e) ? `.${key}` : `[${key === undefined ? ".." : JSON.stringify(key)}]`}`;
    return ts.isIdentifier(e) ? e.text : ts.isCallExpression(e) ? `${nameOf(bare(e.expression))}(..)` : "(..)";
  };

  return (node) => {
    if (isAccess(node) && isWritten(node)) {
      const owner = valueOf(node.expression);
      // `(this as any).__proto__ = new.target.prototype` gives one object a
      // prototype, as `Object.setPrototypeOf(this, ..)` does.
      if (keyOf(node) === "__proto__" && !isPrototype(owner) && !isBuiltIn(owner)) return undefined;
      const member = declared(owner, keyOf(node));
      if (member !== undefined && isFunction(member) && keepsFunction(node)) return undefined;
      const isReplaced = isPrototype(node) || isPrototype(owner)
        || (member !== undefined ? isFunction(member) : isBuiltIn(owner) && !SETTINGS.has(`${objectOf(owner) ?? nameOf(owner)}.${keyOf(node)}`));
      return isReplaced ? `${shortened(nameOf(node))} set by the program` : undefined;
    }
    const callee = ts.isCallExpression(node) ? bare(node.expression) : undefined;
    if (callee === undefined) return undefined;
    const { name, args } = libraryCall(node);
    const target = WRITERS.has(name) ? args[0] : isAccess(callee) && DEFINERS.has(keyOf(callee)) ? bare(callee.expression) : undefined;
    if (target === undefined) return undefined;
    const owner = valueOf(target);
    return isPrototype(owner) || isBuiltIn(owner) ? `${shortened(nameOf(bare(target)))} changed by ${shortened(nameOf(callee))}` : undefined;
  };
}
