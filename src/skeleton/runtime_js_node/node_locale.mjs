// Writes expected_locale.rs: what Node answers for `localeCompare`, the
// `toLocaleString` of numbers and `Date.parse`, which the JavaScript runtime
// is tested on (src/skeleton/runtime_js_node/tests.rs):
//
//   node src/skeleton/runtime_js_node/node_locale.mjs > src/skeleton/runtime_js_node/expected_locale.rs
//
// Run it in the container the samples run in, with its `LC_ALL=C.UTF-8`, and
// commit the result as it is (`cargo fmt` does not read an included file).
// `node node_locale.mjs --more <count>` writes that many further random cases
// of each kind as JSON lines instead, for a longer comparison by hand.

const more = process.argv[2] === "--more" ? Number(process.argv[3]) : 0;

// The same numbers on every run.
let state = more > 0 ? 987654321 : 20240105;
const below = (n) => {
  state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
  return Math.floor((state / 4294967296) * n);
};
const pick = (xs) => xs[below(xs.length)];
const many = (n, make) => Array.from({ length: n }, make);

const rs = (s) => {
  let out = '"';
  for (const ch of s) {
    const c = ch.codePointAt(0);
    if (ch === "\\" || ch === '"') out += `\\${ch}`;
    else if (/[\x20-\x7e¡-¬®-ÿ가-힣∞]/.test(ch)) out += ch;
    else out += `\\u{${c.toString(16)}}`;
  }
  return out + '"';
};
const f = (x) => {
  if (Number.isNaN(x)) return "f64::NAN";
  if (Math.abs(x) === Infinity) return x > 0 ? "f64::INFINITY" : "f64::NEG_INFINITY";
  if (Object.is(x, -0)) return "-0.0";
  const s = String(x);
  return /[.e]/.test(s) ? s : `${s}.0`;
};
const opt = (x) => (x === undefined ? "None" : `Some(${f(x)})`);

// ---------------------------------------------------------- localeCompare

const LATIN = many(256, (_, i) => String.fromCharCode(i));
const OPTIONS = [
  undefined, { sensitivity: "accent" }, { sensitivity: "base" }, { numeric: true }, { numeric: true, sensitivity: "base" },
];
const answers = (a, b) => OPTIONS.map((o) => {
  const answer = a.localeCompare(b, undefined, o);
  if (more === 0 && ["en", "en-US"].some((l) => a.localeCompare(b, l, o) !== answer)) throw new Error("a locale differs");
  return answer;
});

// Pools whose characters often tie at one level and differ at the next.
const POOLS = [
  [..."aAáÁàâäåãªbBæÆeEé"], [..."sSßtT"], [..."oOøØöºdDðÐ"], [..."0123456789"], [..."01a. "], [..."1¹2²3³¼½¾4"],
  [..."a -_.'\u00a0\u00ad\u0000\u0001\u007f\t\n\u0085"], [..."lL·.zcCçnNñyYýÿþÞµ"], [..."가각간갇나낙난힣하아안a"], LATIN,
];
const word = () => {
  const pool = pick(POOLS);
  return many(below(7), () => (below(6) === 0 ? pick(pick(POOLS)) : pick(pool))).join("");
};
const OTHER = { "æ": "ae", "Æ": "AE", "ß": "ss", "¼": "1/4", "\u00a0": " ", "º": "o", "ª": "a", "²": "2", "ð": "d", "ø": "o" };
// A word near `a`: one character's case, accent or form changed, a
// character without weight put in, or an end cut.
const near = (a) => {
  const at = below(a.length + 1);
  const c = a[at] ?? "";
  const rest = a.slice(at + 1);
  const plain = c.normalize("NFD")[0] ?? "";
  const changed = [c.toUpperCase().slice(0, 2), c.toLowerCase(), plain, OTHER[c] ?? c, `${c}\u0002`, `${c}\u00ad`, "", `0${c}`];
  return a.slice(0, at) + pick(changed) + rest;
};
const known = (s) => /^[\u0000-\u00ff가-힣]*$/.test(s);
const pairs = (n) => {
  const out = [];
  while (out.length < n) {
    const a = word();
    const b = below(3) === 0 ? word() : near(below(2) === 0 ? near(a) : a);
    if (a !== b && known(b)) out.push([a, b]);
  }
  return out;
};

// ---------------------------------------------------------------- numbers

const DIGITS = [undefined, 0, 1, 2, 3, 4, 6, 20, 21, 100];
const NUMBERS = [
  0, -0, 1, -1, 12, 999, 1000, -1000, 999999, 1234567, 1234567.891, 0.5, 1.5, 2.5, -2.5, 0.125, 0.375, 1.005, 1.0005, 1.0015, 2.675,
  0.0005, 0.0004999, -0.0001, -0.0005, 999.9995, 999999.9996, 0.1, 0.3, 1 / 3, 2 / 3, 1e20, 1e21, 1e-7, 5e-324, 123456789012345680000,
  9007199254740991, 9007199254740993, 1.7976931348623157e308, NaN, Infinity, -Infinity,
];
// Two shortest forms are equally near: JavaScript takes the even digit, but
// where that form reads back as another number (2 ** -24).
const TIES = [2030270530000000.25, 2030270530000000.75, -1410634390000000.25, 1125899906842624.25, 4503599627370497.5, 1801439850948198.25, 2 ** -24];
const randomNumber = () => {
  const sign = below(4) === 0 ? -1 : 1;
  const kind = below(4);
  if (kind === 0) return (sign * below(1e9)) / 10 ** below(8);
  if (kind === 1) return sign * Number(`${below(2000)}.${below(1000)}5`);
  if (kind === 2) return sign * (below(1e9) / 1e9) * 10 ** (below(30) - 9);
  return sign * below(4e9) * 10 ** below(16);
};
const randomTie = () => (below(2 ** 21) * 2 ** 30 + 2 ** 50 + below(2 ** 30)) + pick([0.25, 0.5, 0.75]);
const format = (n, min, max) => {
  const options = {};
  if (min !== undefined) options.minimumFractionDigits = min;
  if (max !== undefined) options.maximumFractionDigits = max;
  try {
    const text = n.toLocaleString("en-US", options);
    if (new Intl.NumberFormat("en-US", options).format(n) !== text) throw new Error("NumberFormat differs");
    if (n.toLocaleString("en", options) !== text || n.toLocaleString(undefined, options) !== text) throw new Error("a locale differs");
    if (min === undefined && max === undefined && n.toLocaleString() !== text) throw new Error("the default differs");
    return { ok: text };
  } catch (e) {
    return { error: `${e.name}: ${e.message}` };
  }
};
const numbers = [];
for (const n of [...NUMBERS, ...TIES]) for (const [min, max] of [[], [undefined, 0], [undefined, 2], [2, 2]]) numbers.push([n, min, max]);
for (const [min, max] of [
  [5, undefined], [0, undefined], [2, 1], [undefined, -1], [undefined, 101], [undefined, 100], [-1, undefined], [101, 1], [undefined, NaN],
  [NaN, undefined], [undefined, Infinity], [undefined, 2.9], [2.9, 2.1], [undefined, -0.5], [100.5, undefined], [100, 100], [21, 21],
]) numbers.push([1234.5678, min, max]);
const randomFormats = (n) => many(n, () => [randomNumber(), pick(DIGITS), pick(DIGITS)]);

// ------------------------------------------------------------- Date.parse

// The value in UTC and in the zones furthest from it (Manila and Juneau were
// 16 and 15 hours away in the earliest years): the same, or the text needs
// the local time zone.
const parse = (text) => {
  const [utc, ...others] = ["UTC", "Pacific/Kiritimati", "Etc/GMT+12", "Asia/Manila", "America/Juneau"].map((zone) => {
    process.env.TZ = zone;
    return Date.parse(text);
  });
  return others.every((ms) => Object.is(ms, utc)) ? utc : undefined;
};
const DATES = [
  "2024-01-05", "2024-01", "2024", "+002024-01-05", "-000001-01-01", "-000000-01-01", "+275760-09-13", "+275760-09-14", "-271821-04-20",
  "-271821-04-19", "2024-01-05T10:20Z", "2024-01-05T10:20:30Z", "2024-01-05T10:20:30.5Z", "2024-01-05T10:20:30.123456789Z",
  "2024-01-05T10:20:30.0001234567890Z", "2024-01-05T10:20:30.123+09:00", "2024-01-05T10:20:30-0330", "2024-01-05T24:00Z",
  "2024-01-05T24:00:00.000Z", "2024-01-05T24:01Z", "2024-01-05T25:00Z", "2024-01-05T10:60Z", "2024-01-05T10:20:60Z", "2024-01-05T10Z",
  "2024-01-05T10:20:30.Z", "2024-01-05T10:20+24:00", "2024-01-05T10:20+09:60", "2024-01-05T10:20+09", "2024-01-05T10:20Z ",
  "2024-01-05T10:20:30", "2024-01-05T10:20", "2024-01-05T10:20z", "2024-01-05t10:20Z", "2024-01-05 10:20Z", "2024-01-05 10:20:30+09:00",
  "2024-01-05 10:20:30", "2024-01-05 ", " 2024-01-05", "2024-02-30", "2024-02-31T00:00Z", "2023-02-29", "2024-13-01", "2024-00-10",
  "2024-01-32", "2024-01-00", "2024-1-5", "2024/01/05", "01/05/2024", "13/05/2024", "1/2", "12", "32", "", " ", "abc", "hello 1", "hello1",
  "not a date", "Invalid Date", "null", "undefined", "NaN", "0", "1704412800000", "Fri, 05 Jan 2024 10:20:30 GMT", "05 Jan 2024 10:20 UT",
  "Jan 5, 2024", "January 5 2024 10:20 PM GMT", "Jan 5 2024 0:20 AM UTC", "Jan 5 2024 13:20 PM UTC", "5 Jan 24 10:20 EST", "Jan 5 24 PST",
  "Jan 5 2024 10:20:30 GMT+0900 (Korean Standard Time)", "Jan 5 2024 10:20 GMT+9", "Jan 5 2024 10:20 GMT-09:30", "Jan 5 2024 GMT+12345",
  "Jan 5 2024 10:20 +0900", "Jan 5 2024 10::20 Z", "Jan 5 2024 10:20.5 Z", "Jan 5 2024 10:20:30.5 Z", "Jan 32 2024 Z", "2024 Jan 5 Z",
  "2024-01-05T10:20Z\u0000x", "2024-01-05\u0000", "\u30002024-01-05Z", "Jan 5 2024 Z)", "Jan (x (y) z) 5 2024 Z", "Jan 5 2024 (", "2024-01-05Z",
  "2024-01-05+09:00", "2024-01-05T", "T10:20Z", "10:20Z", "2024-01-05T10:20:30Z+1", "Sept 5 2024 UTC", "5 Foo 2024 Z", "1.2.2024 Z",
  "+300000-01-01T00:00", "+275760-09-14T00:00", "-271821-04-19T00:00", "-271821-04-20T00:00", "Jan 5 2024 10:20 +999999999:00", "2024-01-05T10:20\u2212" + "09:00", "２０２４-01-05", "2024년 1월 5일",
];
const PARTS = [
  "2024", "1999", "24", "49", "50", "99", "100", "0", "00", "1", "5", "12", "13", "31", "32", "59", "60", "2024-01-05", "10:20", "10:20:30", "24:00", "24:00:00",
  "10:", "::", ":", "-", "+", ".", ",", "/", " ", " ", " ", "T", "T10:20", "Z", "z", "GMT", "UTC", "ut", "EST", "pdt", "AM", "pm", "Jan", "february", "Mart", "Fri,",
  "foo", "(", ")", "(x)", "+09:00", "-0330", "+9", "+090", "+12345", "123", "1234567890", "0001", ".5", ".123", ".1234", "\t", "\n", "\u00a0", "\u2028", "é", "가",
];
const randomDate = () => {
  if (below(2) === 0) return many(1 + below(8), () => pick(PARTS)).join("");
  const text = pick(DATES);
  const at = below(text.length + 1);
  return text.slice(0, at) + (below(2) === 0 ? pick(PARTS) : "") + text.slice(at + below(3));
};

if (more > 0) {
  const line = (x) => process.stdout.write(JSON.stringify(x) + "\n");
  for (const [a, b] of pairs(more)) line(["compare", a, b, answers(a, b)]);
  const o = (x) => x ?? null;
  for (const [n, min, max] of randomFormats(more)) line(["format", String(n), o(min), o(max), format(n, min, max)]);
  for (const n of many(more, randomTie)) line(["format", String(n), null, 20, format(n, undefined, 20)]);
  for (const text of many(more, randomDate)) {
    const ms = parse(text);
    line(["date", text, ms === undefined ? "local" : String(ms)]);
  }
} else {
  const lines = [
    `// Generated by node_locale.mjs with Node ${process.version}, ICU ${process.versions.icu}. Do not edit; run the script again.`,
    "",
  ];
  const table = (docs, name, type, rows) => {
    lines.push(...docs.map((d) => `/// ${d}`), `pub const ${name}: &[${type}] = &[`, ...rows.map((r) => `    ${r},`), "];", "");
  };
  const signs = (a, b) => `[${answers(a, b).join(", ")}]`;
  const sorted = [...LATIN].sort((a, b) => a.localeCompare(b));
  table(
    ["ASCII and Latin-1 in the order of `localeCompare`, each with its answers", "against the next one: without options, with `accent`, with `base`."],
    "COLLATION", "(&str, [i8; 3])", sorted.map((c, i) => `(${rs(c)}, [${answers(c, sorted[i + 1] ?? c).slice(0, 3).join(", ")}])`),
  );
  table(
    ["`a.localeCompare(b, undefined, options)` without options and with", "`accent`, `base`, `numeric`, and `numeric` with `base`."],
    "COMPARE", "(&str, &str, [i8; 5])", [["l·a", "la"], ["l·", "L·"], ["l\u0002·", "l·"], ["l·z", "lz·"], ...pairs(400)].map(([a, b]) => `(${rs(a)}, ${rs(b)}, ${signs(a, b)})`),
  );
  const list = many(60, word);
  const upTo = (xs) => `&[${xs.map(rs).join(", ")}]`;
  table(
    ["Words, and the same sorted by `localeCompare`, then by it with", "`sensitivity: \"base\"` (words that tie keep their order)."],
    "SORTED", "&[&str]", [list, [...list].sort((a, b) => a.localeCompare(b)), [...list].sort((a, b) => a.localeCompare(b, "en", { sensitivity: "base" }))].map(upTo),
  );
  lines.push("pub type FormatCase = (f64, Option<f64>, Option<f64>, Result<&'static str, &'static str>);");
  table(
    ["`n.toLocaleString(\"en-US\", { minimumFractionDigits, maximumFractionDigits })`:", "the text, or the error."],
    "FORMAT", "FormatCase",
    [...numbers, ...randomFormats(200)].map(([n, min, max]) => {
      const { ok, error } = format(n, min, max);
      return `(${f(n)}, ${opt(min)}, ${opt(max)}, ${error === undefined ? `Ok(${rs(ok)})` : `Err(${rs(error)})`})`;
    }),
  );
  table(
    ["`String(n)` where the shortest digits tie, and near it."], "SHORTEST", "(f64, &str)",
    [...TIES, ...many(40, randomTie), ...many(20, randomNumber)].map((n) => `(${f(n)}, ${rs(String(n))})`),
  );
  table(
    ["`Date.parse(text)`; `None` for text that needs the local time zone (its", "value differs from one zone to another)."],
    "DATE_PARSE", "(&str, Option<f64>)", [...DATES, ...many(150, randomDate)].map((t) => `(${rs(t)}, ${opt(parse(t))})`),
  );
  process.stdout.write(lines.join("\n").trimEnd() + "\n");
}
