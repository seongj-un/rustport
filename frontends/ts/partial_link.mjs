// rustport partial conversion: rewrites chosen functions of a copy of a
// TypeScript project (docs/partial.md).
//
// usage: node partial_link.mjs <copy> <plan.json>
//
// The plan: {"mode": "link" | "watch", "modules": [{"file": "matchcore.ts",
// "functions": [{"id": "matchcore.ts:rank", "name": "rank", "export":
// "f2"}]}]}. Each function is a top-level `function` declaration or a
// `const` bound to an arrow or function expression.
//
// - link: the function keeps its declaration, type parameters, parameter
//   list and return type; its body becomes one call into the Rust
//   extension (`require("./rustport.node")`, through the copy's
//   `__rustport_link.cjs`), and the original body stays below as the
//   function `__rustport_orig_<name>`, which the call goes back to when a
//   value cannot cross or the Rust code ends in an exception or a panic.
//   The module's first statement imports the helper's namespace (ESM) or
//   requires it (CommonJS), as Node runs the file, and each stub takes its
//   `default` or, when there is none, the module itself (`LINK`); the
//   module registers each linked function with the helper at its end for
//   the function comparison.
// - watch: the body calls `partial_hooks.mjs`'s watch with the original
//   (suggest's argument types and changed arguments, the comparison's
//   capture). Only rustport runs a watched copy.
//
// Type annotations stay, so the copy runs with Node's type stripping and
// compiles with tsc (the helper and `rustport.node` go beside tsc's output
// as they are beside the source). A function that goes back costs one
// frame more than the original (the stub and the original). Exit codes: 0
// written, 1 a function cannot be rewritten, 2 usage or I/O errors.

import "./node_version.mjs";
import { copyFileSync, existsSync, lstatSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const HELPER = "__rustport_link.cjs";

function fail(message, code = 1) {
  process.stderr.write(`partial_link: ${message}\n`);
  process.exit(code);
}

const args = process.argv.slice(2);
if (args.length !== 2) fail("usage: node partial_link.mjs <copy> <plan.json>", 2);
const copy = realpathSync(args[0]);
const plan = JSON.parse(readFileSync(args[1], "utf8"));
if (plan.mode !== "link" && plan.mode !== "watch") fail("the plan's mode is link or watch", 2);
const IDENT = /^[A-Za-z_$][A-Za-z0-9_$]*$/;

// The helper's `module.exports`, however the module was compiled: Node's
// ES import of a CommonJS file and tsc's `esModuleInterop` put it under
// `default`; `require` and tsc's CommonJS without `esModuleInterop` give it
// as it is (a default import would read an absent `.default` there: issue
// #94). Read in each stub, not once at the top: a module cycle can call a
// linked function before this module's own statements ran, and the
// namespace binding is set by then.
const LINK = "(__rp_link_ns as any).default ?? __rp_link_ns";

/** Whether Node runs `rel` (in the copy) as an ES module. */
function isModule(rel, sf) {
  if (rel.endsWith(".mts")) return true;
  if (rel.endsWith(".cts")) return false;
  let dir = path.dirname(path.join(copy, rel));
  for (;;) {
    const manifest = path.join(dir, "package.json");
    if (existsSync(manifest)) {
      try {
        const type = JSON.parse(readFileSync(manifest, "utf8")).type;
        if (type === "module") return true;
        if (type === "commonjs") return false;
      } catch {
        // An unreadable package.json decides nothing.
      }
      break;
    }
    if (dir === copy) break;
    dir = path.dirname(dir);
  }
  // No "type": Node looks at the syntax.
  return sf.statements.some((s) => ts.isImportDeclaration(s) || ts.isExportDeclaration(s) || ts.isExportAssignment(s)
    || (ts.canHaveModifiers(s) && (ts.getModifiers(s) ?? []).some((m) => m.kind === ts.SyntaxKind.ExportKeyword)));
}

/** The pieces of a function: type parameters, parameters, return type, body. */
function partsOf(fn, sf) {
  const text = (n) => n.getText(sf);
  return {
    typeParams: fn.typeParameters ? `<${fn.typeParameters.map(text).join(", ")}>` : "",
    params: fn.parameters.map(text).join(", "),
    returns: fn.type ? `: ${text(fn.type)}` : "",
    body: fn.body,
    isAsync: (ts.getModifiers(fn) ?? []).some((m) => m.kind === ts.SyntaxKind.AsyncKeyword),
    star: fn.asteriskToken !== undefined,
  };
}

function rewrite(module) {
  const rel = module.file;
  const full = path.join(copy, rel);
  const real = realpathSync(full);
  if (!real.startsWith(copy + path.sep) || lstatSync(full).isSymbolicLink()) fail(`${rel}: not a file of the copy`, 2);
  const text = readFileSync(full, "utf8");
  const sf = ts.createSourceFile(rel, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  if (/\b__r(ustport|p)_/.test(text)) fail(`${rel}: the file already uses rustport's names (__rp_, __rustport_)`);
  const top = new Map();
  for (const s of sf.statements) {
    if (ts.isFunctionDeclaration(s) && s.name && s.body) top.set(s.name.text, { fn: s, arrow: false });
    if (ts.isVariableStatement(s) && (s.declarationList.flags & ts.NodeFlags.Const)) {
      for (const d of s.declarationList.declarations) {
        if (ts.isIdentifier(d.name) && d.initializer
          && (ts.isArrowFunction(d.initializer) || ts.isFunctionExpression(d.initializer))) {
          top.set(d.name.text, { fn: d.initializer, arrow: ts.isArrowFunction(d.initializer) });
        }
      }
    }
  }
  const edits = [];
  const originals = [];
  const registers = [];
  for (const f of module.functions) {
    if (!IDENT.test(f.name)) fail(`${rel}: not a name: ${f.name}`, 2);
    const found = top.get(f.name);
    if (!found) fail(`${rel}: no top-level function ${f.name}`);
    const { fn, arrow } = found;
    const p = partsOf(fn, sf);
    const names = [];
    const passed = [];
    for (const param of fn.parameters) {
      if (!ts.isIdentifier(param.name)) fail(`${rel}: ${f.name} has a destructuring parameter`);
      names.push(param.name.text);
      passed.push(param.dotDotDotToken ? `...${param.name.text}` : param.name.text);
    }
    const key = JSON.stringify(f.id);
    const orig = `__rustport_orig_${f.name}`;
    let stub;
    if (plan.mode === "link") {
      if (!/^f[0-9]+$/.test(f.export ?? "")) fail(`${rel}: ${f.name} has no extension name`, 2);
      if (p.isAsync || p.star) fail(`${rel}: ${f.name} is async or a generator`);
      if (fn.parameters.some((param) => param.dotDotDotToken)) fail(`${rel}: ${f.name} has a rest parameter`);
      const list = passed.join(", ");
      stub = [
        "{",
        `  const __rp_link = ${LINK};`,
        `  const __rp_answer = __rp_link.ext.${f.export}(${list});`,
        "  if (__rp_answer[0] === 0) return __rp_answer[1];",
        "  let __rp_result;",
        "  try {",
        `    __rp_result = ${orig}(${list});`,
        "  } catch (__rp_error) {",
        `    __rp_link.back(${key}, __rp_answer, true, __rp_error);`,
        "    throw __rp_error;",
        "  }",
        `  __rp_link.back(${key}, __rp_answer, false, undefined);`,
        "  return __rp_result;",
        "}",
      ].join("\n");
      registers.push(`__rp_link.register(${key}, ${f.name}, ${orig});`);
    } else {
      const self = arrow ? "undefined" : "this";
      stub = `{\n  return (globalThis as any)[Symbol.for("rustport.hooks")].watch(${key}, ${orig}, ${self}, [${passed.join(", ")}], ${JSON.stringify(names)});\n}`;
    }
    const body = fn.body;
    const original = ts.isBlock(body) ? body.getText(sf) : `{\n  return (${body.getText(sf)});\n}`;
    originals.push(`\n\n${p.isAsync ? "async " : ""}function${p.star ? "*" : ""} ${orig}${p.typeParams}(${p.params})${p.returns} ${original}\n`);
    if (arrow) {
      // `(params): T => expr` becomes `(params): T => { stub }`.
      const arrowStart = fn.equalsGreaterThanToken.getStart(sf);
      edits.push([arrowStart, body.getEnd(), `=> ${stub}`]);
    } else {
      edits.push([body.getStart(sf), body.getEnd(), stub]);
    }
  }
  // The original functions go at the end (declarations are hoisted), then
  // the registrations.
  const registered = registers.length
    ? `\n{\n  const __rp_link = ${LINK};\n  ${registers.join("\n  ")}\n}\n`
    : "";
  edits.push([text.length, text.length, originals.join("") + registered]);
  if (plan.mode === "link") {
    // The helper is the module's first import, after a `#!` line and any
    // directive prologue.
    let at = 0;
    if (text.startsWith("#!")) at = text.indexOf("\n") + 1;
    for (const s of sf.statements) {
      if (ts.isExpressionStatement(s) && ts.isStringLiteral(s.expression)) at = s.getEnd();
      else break;
    }
    const depth = rel.split("/").length - 1;
    const helper = depth === 0 ? `./${HELPER}` : `${"../".repeat(depth)}${HELPER}`;
    const line = isModule(rel, sf)
      ? `import * as __rp_link_ns from ${JSON.stringify(helper)}; // rustport partial conversion (docs/partial.md)\n`
      : `const __rp_link_ns = require(${JSON.stringify(helper)}); // rustport partial conversion (docs/partial.md)\n`;
    edits.push([at, at, (at > 0 ? "\n" : "") + line]);
  }
  edits.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const pieces = [];
  let cursor = 0;
  for (const [start, end, replacement] of edits) {
    if (start < cursor) fail(`${rel}: overlapping edits`);
    pieces.push(text.slice(cursor, start), replacement);
    cursor = end;
  }
  pieces.push(text.slice(cursor));
  writeFileSync(full, pieces.join(""));
}

/** The helper's types, for a project that compiles with tsc. */
const HELPER_TYPES = `// rustport partial conversion (docs/partial.md): the linking code's types.
declare const link: {
  readonly ext: { readonly [name: string]: (...args: any[]) => [number, any] };
  back(key: string, answer: [number, any], raised: boolean, error: unknown): void;
  register(key: string, linked: Function, original: Function): void;
  lookup(key: string): { linked: Function; original: Function } | undefined;
};
export = link;
`;

for (const module of plan.modules) rewrite(module);
if (plan.mode === "link") {
  const here = path.dirname(fileURLToPath(import.meta.url));
  copyFileSync(path.join(here, "partial_link_helper.cjs"), path.join(copy, HELPER));
  writeFileSync(path.join(copy, HELPER.replace(/\.cjs$/, ".d.cts")), HELPER_TYPES);
}
