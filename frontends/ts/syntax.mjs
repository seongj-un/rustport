// Small questions about expressions that need no type checker.

import ts from "typescript";

export const isWrapper = (e) => ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e) || ts.isAsExpression(e)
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

/** How much of the source a message shows. */
const EXCERPT_CHARS = 120;
/** The beginning of `text`, as much as that. */
export const shortened = (text) => [...text].slice(0, EXCERPT_CHARS).join("");
/** A member called `key` as the source reads it: `.max`, `["a b"]`. JSON
 * escapes half a character, which the IR may not have. */
export const memberText = (key) => (/^[\p{ID_Start}$_][\p{ID_Continue}$]*$/u.test(key) ? `.${key}` : `[${JSON.stringify(key)}]`);

/** `name` of `x.name` and `x["name"]`; `undefined` for a key only the
 * running program knows. */
export const keyOf = (access) => (ts.isPropertyAccessExpression(access) ? access.name.text
  : ts.isStringLiteralLike(access.argumentExpression) || ts.isNumericLiteral(access.argumentExpression) ? access.argumentExpression.text : undefined);
