// Which function of `Object`, `Reflect` or `JSON` a call calls, by whatever
// name: `Object.assign(..)`, `const { assign } = Object`, `const extend =
// Object.assign`, `globalThis.Object.assign(..)`, `Object.assign.call(..)`.

import ts from "typescript";

import { bare, isAccess, keyOf } from "./syntax.mjs";

/** The object that has the functions of an interface or a namespace of the
 * library. */
const OWNERS = new Map([["ObjectConstructor", "Object"], ["Reflect", "Reflect"], ["JSON", "JSON"]]);
const NONE = { name: undefined, args: [] };

/** `(call) => { name, args }`: the function (`Object.assign`), `undefined`
 * for any other one, and the arguments it gets. `isOwn` tells the files of
 * the program. */
export function libraryCalls(checker, isOwn) {
  const nameOf = (e) => {
    e = bare(e);
    const owner = isAccess(e) ? bare(e.expression) : undefined;
    const isGlobal = owner !== undefined && ts.isIdentifier(owner) && [...OWNERS.values()].includes(owner.text)
      && !checker.getSymbolAtLocation(owner)?.declarations?.some((d) => isOwn(d.getSourceFile()));
    if (isGlobal) return keyOf(e) === undefined ? undefined : `${owner.text}.${keyOf(e)}`;
    // The program may add a signature of its own (`declare global`).
    const decl = checker.getTypeAtLocation(e).symbol?.declarations?.find((d) => !isOwn(d.getSourceFile()));
    if (decl?.name === undefined) return undefined;
    const holder = OWNERS.get((ts.isModuleBlock(decl.parent) ? decl.parent.parent : decl.parent).name?.text);
    return holder && `${holder}.${decl.name.text}`;
  };
  return (call) => {
    const callee = bare(call.expression);
    const name = nameOf(callee);
    if (name !== undefined) return { name, args: [...call.arguments ?? []] };
    const by = isAccess(callee) ? keyOf(callee) : undefined;
    const through = by === "call" || by === "apply" ? nameOf(callee.expression) : undefined;
    if (through === undefined) return NONE;
    if (by === "call") return { name: through, args: call.arguments.slice(1) };
    const list = call.arguments[1] && bare(call.arguments[1]);
    return { name: through, args: list && ts.isArrayLiteralExpression(list) ? [...list.elements] : [] };
  };
}
