// Writes expected_log.rs: what Node's `console.log` prints for values that
// are not one text, which the JavaScript runtime is tested on
// (src/skeleton/runtime_js_node/tests.rs):
//
//   node src/skeleton/runtime_js_node/node_log.mjs > src/skeleton/runtime_js_node/expected_log.rs
//
// Commit the result as it is (`cargo fmt` does not read an included file).

import { format } from "node:util";

// A value as JSON, which the test reads: ["undefined"], ["null"],
// ["boolean", true], ["number", "-0"], ["text", "a"], ["date", 0] (`null`
// for an invalid one), ["array", [..]], ["object", [["key", ..], ..]] and
// ["class", "Name", [["key", ..], ..]].
const undef = ["undefined"], nil = ["null"], yes = ["boolean", true];
const num = (n) => ["number", Object.is(n, -0) ? "-0" : String(n)];
const text = (s) => ["text", s];
const date = (ms) => ["date", ms];
const list = (...items) => ["array", items];
const object = (fields) => ["object", Object.entries(fields)];
const made = (name, fields) => ["class", name, Object.entries(fields)];

const valueOf = ([kind, a, b]) => {
  const fill = (target, fields) => {
    for (const [key, value] of fields) Object.defineProperty(target, key, { value: valueOf(value), enumerable: true, writable: true, configurable: true });
    return target;
  };
  switch (kind) {
    case "undefined": return undefined;
    case "null": return null;
    case "number": return Number(a);
    case "date": return new Date(a ?? NaN);
    case "array": return a.map(valueOf);
    case "object": return fill({}, a);
    case "class": return fill(new ({ [a]: class {} })[a](), b);
    default: return a;
  }
};

// The same values on every run.
let state = 20241224;
const below = (n) => {
  state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
  return Math.floor((state / 4294967296) * n);
};
const many = (n, make) => Array.from({ length: n }, (_, i) => make(i));
const pick = (items) => items[below(items.length)];

const task = (id, title, more = {}) => object({ id: num(id), title: text(title), done: yes, ...more });
const BY_HAND = [
  [], [text("")], [num(3)], [num(-0)], [num(NaN), num(Infinity), num(1e21), num(1e-7), num(0.1)], [yes], [undef], [nil],
  [text("a"), num(1), text("b"), yes, nil, undef], [text("it's"), text("a\nb")], [num(1), text("%s"), num(2)],
  [text("100%"), num(1)], [text("50% of"), num(2)], [text("% d"), num(1)], [text("%x"), num(1)],
  [date(0)], [date(null)], [text("at"), date(1704412800123)], [date(-62198755200000)], [date(253402300800000)],
  [list()], [object({})], [made("Task", {})], [list(list(), object({}), made("Task", {}))],
  [list(text("a"), text("it's"), text("\"it's\""), text("`\"it's\"`"), text("${'\"}"), text("\\"), text("\u001b[1m\u0000\u007f\u0085\b\t\f\r\n"))],
  [list(undef, nil, yes, num(-0), date(0), date(null))],
  [object({ a: num(1), "b-c": num(2), $d: num(3), _e1: num(4), "1a": num(5), 한글: num(6), "": num(7), "it's": num(8), "a b": num(9) })],
  [["object", [["b", num(1)], ["10", num(2)], ["2", num(3)], ["01", num(4)], ["__proto__", num(5)], ["4294967295", num(6)], ["4294967294", num(7)]]]],
  [task(1, "Buy milk")], [text("Added:"), task(1, "Buy milk", { note: undef })], [made("Task", { id: num(1), title: text("a"), at: date(0) })],
  [task(1, "a title that is long enough to break the line at column 72, no 76")],
  ...[...Array(8)].map((_, i) => [object({ title: text("x".repeat(48 + i)), n: num(1) })]),
  ...[...Array(8)].map((_, i) => [list(text("x".repeat(30 + i)), text("y".repeat(28)))]),
  [list(...many(3, (i) => task(i, `task ${i}`)))], [object({ tasks: list(...many(3, (i) => task(i, `task ${i}`))) })],
  [object({ a: object({ b: object({ c: object({ d: num(1) }), e: list(num(1)), f: made("Deep", { x: num(1) }), g: object({}), h: list() }) }) })],
  [list(list(list(list(num(1)))))], [object({ a: object({ b: object({}) }) })], [object({ a: object({ b: object({ c: object({}) }) }) })],
  ...[6, 7, 20, 100, 101, 102, 150].map((n) => [list(...many(n, num))]),
  [list(...many(30, (i) => num(i * i - 200)))], [list(...many(7, (i) => num(i / 3)))], [list(...many(8, () => yes))],
  [list(...many(27, (i) => text("abcdefghij".slice(0, (i * 7) % 11))))], [list(...many(120, (i) => text(`item ${i}`)))],
  [list(...many(9, (i) => text(["가나다", "é", "😀", "ab", "✅ 끝", "ｆ", "e\u0301", "漢字", "─│"][i])))],
  [list(...many(8, (i) => task(i, "a")))], [list(...many(8, () => object({ a: text("x".repeat(80)) })))], [list(...many(8, (i) => list(num(i), num(i + 1))))],
  [list(...many(7, (i) => (i === 3 ? undef : num(i))))], [list(...many(10, (i) => text("x".repeat(i === 4 ? 40 : 2))))],
  [object({ text: text(`first line\nsecond line ${"x".repeat(60)}\n`) })], [object({ text: text("short\ntext") })], [list(text("a".repeat(90)), text("b\n".repeat(20)))],
  [object({ scores: list(...many(26, (i) => num(i * 1000))), names: list(...many(12, (i) => text(`name ${i}`))) })],
];

const TEXTS = ["", "a", "ab", "it's", "a longer text of thirty letters", "한글", "두 줄\n글", "😀", "x".repeat(75), "\"q\"", "2024-01-05", "a\\b"];
const KEYS = ["id", "title", "done", "note", "createdAt", "a-b", "7", "tags", "owner", "price"];
const random = (level) => {
  const kind = below(level > 3 ? 7 : 12);
  if (kind < 2) return text(pick(TEXTS));
  if (kind < 4) return num(pick([0, -0, 1, 42, -7, 0.5, 1234.5678, 1e21]) * pick([1, 1, 10]));
  if (kind === 4) return pick([yes, ["boolean", false]]);
  if (kind === 5) return pick([undef, nil]);
  if (kind === 6) return date(pick([0, 1704412800123, null]));
  if (kind < 9) {
    const one = random(level + 1);
    const isSame = below(2) === 0;
    return list(...many(pick([0, 1, 2, 3, 6, 7, 9, 14, 27]), () => (isSame && one[0] === "number" ? num(below(5000)) : isSame ? one : random(level + 1))));
  }
  const fields = {};
  for (let i = below(6); i > 0; i--) fields[pick(KEYS)] = random(level + 1);
  return kind === 11 ? made(pick(["Task", "Todo", "Shelf"]), fields) : object(fields);
};
const row = (args) => [JSON.stringify(args), format(...args.map(valueOf))];
const rows = [...BY_HAND.map(row), ...many(260, () => row(many(1 + below(3), () => random(0)))).filter((texts) => texts.join("").length < 1600)];

const rs = (s) => `"${s.replace(/["\\\n]|[\p{C}\p{M}]/gu, (c) => (c === "\n" ? "\\n" : c === "\"" || c === "\\" ? `\\${c}` : `\\u{${c.codePointAt(0).toString(16)}}`))}"`;
console.log(`// Generated by node_log.mjs with Node ${process.version}. Do not edit; run the script again.

/// The arguments of \`console.log\` as JSON (see node_log.mjs) and the text it
/// prints, written by hand and at random.
pub const LOGS: &[(&str, &str)] = &[`);
for (const line of new Set(rows.map((texts) => `    (${texts.map(rs).join(", ")}),`))) console.log(line);
console.log("];");
