// What may run after what in one function, for the rules that ask whether an
// object changes or is used later (issues #232 and #272). Further down in the
// source is not later: `return { flags, error }` in a loop is the last thing
// its function does with `flags`, whatever the rest of the loop adds to it.

import ts from "typescript";

import { bare, isWrapper } from "./syntax.mjs";

/** The ways a statement ends: at its end, with `return`, with `throw` (and
 * `process.exit(1)`), or `break`, `continue` and those with a label (`break
 * rows`). */
const NEXT = "next";
const ON = new Set([NEXT]);
const RETURNS = new Set(["return"]);
const THROWS = new Set(["throw"]);
/** `return { rows }`: with the object made nothing is left to throw, so no
 * `catch` around it runs. */
const GIVES = new Set(["give"]);

const join = (...sets) => {
  const some = sets.filter((set) => set.size > 0);
  return some.every((set) => set === some[0]) ? some[0] ?? sets[0] : new Set(some.flatMap((set) => [...set]));
};
const without = (set, keys) => (keys.some((key) => set.has(key)) ? new Set([...set].filter((key) => !keys.includes(key))) : set);
const holds = (outer, node) => outer !== undefined && outer.pos <= node.pos && node.end <= outer.end;
const within = (node, outer) => outer !== undefined && ts.findAncestor(node, (n) => n === outer) !== undefined;

/** `runsAtOnce(fn)` says whether `fn` is the callback of a library call that
 * is done with it when it returns. */
export function runOrder({ checker, runsAtOnce }) {
  const known = new Map();
  /** The ways out of a statement, or a clause of a `switch`, that begins. */
  const exits = (node) => {
    if (!known.has(node)) known.set(node, exitsOf(node));
    return known.get(node);
  };
  const exitsOf = (node) => {
    if (ts.isReturnStatement(node)) return RETURNS;
    if (ts.isThrowStatement(node)) return THROWS;
    if (ts.isExpressionStatement(node)) {
      return ts.isCallExpression(bare(node.expression)) && checker.getTypeAtLocation(node.expression).flags & ts.TypeFlags.Never ? THROWS : ON;
    }
    if (ts.isBreakOrContinueStatement(node)) return new Set([`${ts.isBreakStatement(node) ? "break" : "continue"}${node.label ? ` ${node.label.text}` : ""}`]);
    if (partsOf(node) !== undefined) return listOf(node).from[0];
    if (ts.isIfStatement(node)) return join(exits(node.thenStatement), node.elseStatement ? exits(node.elseStatement) : ON);
    if (ts.isIterationStatement(node, false)) {
      const ways = exits(node.statement);
      return join(without(ways, [NEXT, "break", ...roundsOf(node)]), isEndless(node) && !ways.has("break") ? new Set() : ON);
    }
    if (ts.isLabeledStatement(node)) return pastLabel(node, exits(node.statement));
    if (ts.isSwitchStatement(node)) {
      const { clauses } = node.caseBlock;
      const ways = pastSwitch(join(...clauses.map((clause) => without(exits(clause), [NEXT])), new Set()));
      return clauses.some(ts.isDefaultClause) && !exits(clauses.at(-1)).has(NEXT) ? ways : join(ways, ON);
    }
    if (ts.isTryStatement(node)) return pastFinally(node, join(exits(node.tryBlock), node.catchClause ? exits(node.catchClause.block) : THROWS));
    return ON;
  };

  /** What runs one after the other in `node`. */
  const partsOf = (node) => (ts.isCaseBlock(node) ? node.clauses
    : ts.isBlock(node) || ts.isSourceFile(node) || ts.isModuleBlock(node) || ts.isCaseOrDefaultClause(node) ? node.statements : undefined);
  /** For such a list: the place of each part, the ways out `from` each of
   * them to the end, and how many before it (`ends`) never go on. */
  const lists = new Map();
  const listOf = (node) => {
    if (!lists.has(node)) {
      const parts = partsOf(node);
      const [from, ends] = [[], [0]];
      from[parts.length] = ON;
      for (let i = parts.length - 1; i >= 0; i--) {
        const ways = exits(parts[i]);
        from[i] = ways === ON ? from[i + 1] : ways.has(NEXT) ? join(without(ways, [NEXT]), from[i + 1]) : ways;
      }
      parts.forEach((part, i) => ends.push(ends[i] + (exits(part).has(NEXT) ? 0 : 1)));
      lists.set(node, { places: new Map(parts.map((part, i) => [part, i])), from, ends });
    }
    return lists.get(node);
  };

  const isEndless = (loop) => (ts.isForStatement(loop) ? loop.condition === undefined
    : !ts.isForInStatement(loop) && !ts.isForOfStatement(loop) && bare(loop.expression).kind === ts.SyntaxKind.TrueKeyword);
  /** The ways of the code of a loop that begin its next round. */
  const roundsOf = (loop) => {
    const ways = ["continue"];
    for (let at = loop.parent; ts.isLabeledStatement(at); at = at.parent) ways.push(`continue ${at.label.text}`);
    return ways;
  };
  const goesRound = (loop, ways) => [NEXT, ...roundsOf(loop)].some((way) => ways.has(way));
  const pastLabel = ({ label }, ways) => (ways.has(`break ${label.text}`) ? join(without(ways, [`break ${label.text}`]), ON) : ways);
  const pastSwitch = (ways) => (ways.has("break") ? join(without(ways, ["break"]), ON) : ways);
  const pastFinally = ({ finallyBlock }, ways) => {
    if (finallyBlock === undefined) return ways;
    const last = exits(finallyBlock);
    return last.has(NEXT) ? join(ways, without(last, [NEXT])) : last;
  };

  /** The ways out of `p` once its part `at` has ended in `ways`. */
  const past = (at, p, ways) => {
    if (partsOf(p) !== undefined) return ways.has(NEXT) ? join(without(ways, [NEXT]), listOf(p).from[(listOf(p).places.get(at) ?? -1) + 1]) : ways;
    if (ts.isIfStatement(p)) return at === p.expression ? exits(p) : ways;
    if (ts.isIterationStatement(p, false)) {
      if (at !== p.statement) return exits(p);
      const out = without(ways, [NEXT, "break", ...roundsOf(p)]);
      return join(out, ways.has("break") ? ON : out, goesRound(p, ways) ? exits(p) : out);
    }
    if (ts.isLabeledStatement(p)) return pastLabel(p, ways);
    if (ts.isSwitchStatement(p)) return at === p.expression ? exits(p) : pastSwitch(ways);
    if (ts.isTryStatement(p)) {
      if (at === p.finallyBlock) return ways.has(NEXT) ? join(ways, exits(p)) : ways;
      return pastFinally(p, at === p.tryBlock && p.catchClause && ways !== GIVES ? join(ways, exits(p.catchClause.block)) : ways); // what is below may throw
    }
    return ts.isReturnStatement(p) || ts.isThrowStatement(p) || ts.isExpressionStatement(p) ? exits(p) : ways;
  };
  /** Whether `b`, further down in `p`, runs once `at` has ended in `ways`. */
  const reaches = (at, p, ways, b) => {
    if (partsOf(p) !== undefined) {
      const { places, ends } = listOf(p);
      while (b.parent !== p) b = b.parent;
      return ways.has(NEXT) && ends[places.get(b)] === ends[(places.get(at) ?? -1) + 1];
    }
    if (ts.isIfStatement(p)) return at === p.expression;
    if (ts.isConditionalExpression(p)) return at === p.condition;
    if (ts.isTryStatement(p) && ways === GIVES) return p.finallyBlock !== undefined && holds(p.finallyBlock, b);
    return !ts.isDoStatement(p) || goesRound(p, ways);
  };
  /** Goes up from `a` to the function around it while `isDone(at, p, ways)`,
   * asked for each `at` in its parent `p`, gives undefined. */
  const upFrom = (a, isDone) => {
    let [at, ways, isMade] = [a, ON, !ts.isCallExpression(a)];
    for (let p = a.parent; p !== undefined; [at, p] = [p, p.parent]) {
      let done = isDone(at, p, ways);
      if (done === undefined && ts.isCaseClause(p) && at === p.expression) { // any `case` may be next
        p = p.parent.parent;
        at = p.expression;
        done = isDone(at, p, ways);
      }
      if (done !== undefined || ts.isFunctionLike(p)) return done;
      ways = ts.isReturnStatement(p) && isMade ? GIVES : past(at, p, ways);
      isMade &&= isWrapper(p) || ts.isObjectLiteralElement(p) || ts.isObjectLiteralExpression(p) || ts.isArrayLiteralExpression(p) || ts.isConditionalExpression(p);
    }
    return undefined;
  };
  const leadsTo = (a, b) => b.pos >= a.end && (upFrom(a, (at, p, ways) => {
    if (p.end < b.end) return undefined;
    return ts.isCaseClause(p) && at === p.expression ? true : reaches(at, p, ways, b);
  }) ?? true);

  /** The function around `node`, or the file that runs it. */
  const homeOf = (node) => ts.findAncestor(node.parent, (n) => ts.isFunctionLike(n) || ts.isSourceFile(n));
  /** Whether a loop runs `node` every time: `rows` of `for (const row of
   * rows)` it runs once. */
  const repeats = (loop, node) => ts.isIterationStatement(loop, false) && holds(loop, node)
    && !holds(ts.isForStatement(loop) ? loop.initializer : ts.isForOfStatement(loop) || ts.isForInStatement(loop) ? loop.expression : undefined, node);
  /** Whether a loop that does not make `made` anew runs `b` after `a` once
   * more: `rows.forEach((row) => ..)` is one, and one that `a` leaves
   * (`return`, `break`) is not. */
  const comesRound = (a, b, made) => {
    const isNear = made?.getSourceFile() === a.getSourceFile();
    return upFrom(a, (at, p, ways) => {
      if (isNear && holds(p, made) && !(ts.isForStatement(p) && holds(p.initializer, made))) return false;
      if (ts.isFunctionLike(p)) return runsAtOnce(p) && [NEXT, "return", "give"].some((way) => ways.has(way));
      return (repeats(p, a) && repeats(p, b) && (at !== p.statement || goesRound(p, ways))) || undefined;
    }) ?? false;
  };
  /** Whether `b` may run after `a` in one run of the function both are in,
   * where `made` declares the object. */
  const follows = (a, b, made) => leadsTo(a, b) || (a !== b && within(a, b)) || comesRound(a, b, made);

  /** `node` and the calls around it that run it at once, by the function,
   * or the file, each is in. */
  const runsIn = (node) => {
    const places = new Map();
    for (let home = homeOf(node); ; home = homeOf(node)) {
      places.set(home, node);
      if (ts.isSourceFile(home) || !runsAtOnce(home)) return places;
      node = home.parent;
    }
  };
  /** The same for any two places: true where nothing tells their order. Of
   * two files the one that makes the object has run when the other uses it. */
  const mayFollow = (a, b, made) => {
    const [first, second] = [runsIn(a), runsIn(b)];
    for (const [home, at] of first) if (second.has(home)) return at === second.get(home) || follows(at, second.get(home), made);
    return !([...first.keys()].some(ts.isSourceFile) && second.has(made?.getSourceFile()));
  };

  return { follows, comesRound, mayFollow, within };
}
