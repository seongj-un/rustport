// Unions told apart by a boolean or a number, and type parameters that are
// keys of a Map or elements of a Set (issue #162).

type Result<T> = { ok: true; value: T } | { ok: false; reason: string };

type Reply =
  | { status: 200; body: string }
  | { status: 301 | 302; to: string }
  | { status: 404 };

interface Found {
  id: number;
  found: true;
  note?: string;
}

interface Missing {
  id: number;
  found: false;
}

/** The tag is not the first field: the JSON keeps the order. */
type Lookup = Found | Missing;

class Registry<K> {
  private counts = new Map<K, number>();
  private seen = new Set<K>();

  add(key: K): number {
    this.seen.add(key);
    const next = (this.counts.get(key) ?? 0) + 1;
    this.counts.set(key, next);
    return next;
  }

  top(): K | null {
    let best: K | null = null;
    let most = 0;
    for (const [key, count] of this.counts) {
      if (count > most) {
        best = key;
        most = count;
      }
    }
    return best;
  }

  size(): number {
    return this.seen.size;
  }
}

/** Its `K` is a key because `Registry` and `Table` have it as one. */
interface Shelf<K, V> {
  uses: Registry<K>;
  rows: Table<K, V>;
}

type Table<K, V> = Map<K, V[]>;

function parse(text: string): Result<number> {
  const value = Number(text);
  return Number.isNaN(value) ? { ok: false, reason: `not a number: ${text}` } : { ok: true, value };
}

function double(result: Result<number>): Result<number> {
  return result.ok ? { ok: true, value: result.value * 2 } : result;
}

function route(path: string): Reply {
  if (path === "/") return { status: 200, body: "home" };
  if (path === "/old") return { status: 301, to: "/" };
  if (path === "/tmp") return { status: 302, to: "/old" };
  return { status: 404 };
}

function describe(reply: Reply): string {
  switch (reply.status) {
    case 200:
      return reply.body;
    case 404:
      return "nothing";
    default:
      return `${reply.status} to ${reply.to}`;
  }
}

function lookup(id: number): Lookup {
  if (id > 2) return { id, found: false };
  return id === 2 ? { id, found: true, note: "last" } : { id, found: true };
}

function put(shelf: Shelf<string, number>, key: string, value: number): number {
  const row = shelf.rows.get(key);
  if (row) row.push(value);
  else shelf.rows.set(key, [value]);
  return shelf.uses.add(key);
}

function main(): void {
  console.log(JSON.stringify(["12", "x", "-0.5"].map(parse)));
  console.log(JSON.stringify(double(parse("4"))), JSON.stringify(double(parse("four"))));
  for (const path of ["/", "/old", "/tmp", "/none"]) {
    const reply = route(path);
    console.log(reply.status, describe(reply), JSON.stringify(reply));
  }
  console.log(JSON.stringify([1, 2, 3].map(lookup)));

  const shelf: Shelf<string, number> = { uses: new Registry<string>(), rows: new Map<string, number[]>() };
  const uses = [put(shelf, "b", 1), put(shelf, "a", 2), put(shelf, "b", 3)];
  console.log(uses.join(","), shelf.uses.top(), shelf.uses.size(), [...shelf.rows.values()].map((r) => r.join("+")).join(" "));
  const flags = new Registry<boolean>();
  console.log(flags.top(), flags.add(true), flags.add(false), flags.add(true), flags.top());
}

main();
