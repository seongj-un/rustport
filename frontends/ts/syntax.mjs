// Small questions about expressions that need no type checker.

import ts from "typescript";

const isWrapper = (e) => ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e) || ts.isAsExpression(e)
  || ts.isSatisfiesExpression(e) || ts.isTypeAssertionExpression(e);
/** `e` without parentheses, `!`, `as T`, `<T>` and `satisfies T`. */
export function bare(e) {
  while (isWrapper(e)) e = e.expression;
  return e;
}
/** The expression `e` is the inside of, with the same around it. */
export function wrapped(e) {
  while (isWrapper(e.parent)) e = e.parent;
  return e;
}

export const isAccess = (node) => ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node);

/** `name` of `x.name` and `x["name"]`; `undefined` for a key only the
 * running program knows. */
export const keyOf = (access) => (ts.isPropertyAccessExpression(access) ? access.name.text
  : ts.isStringLiteralLike(access.argumentExpression) || ts.isNumericLiteral(access.argumentExpression) ? access.argumentExpression.text : undefined);
