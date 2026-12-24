// Every way a JSON.parse result gets a type of the program. The comment at
// the end of a line says whether the frontend lists it (`read`) or not, and
// where a key the type does not declare could be seen (`read, whole`).

type Level = "low" | "high";

interface Todo {
  id: number;
  title: string;
  done: boolean;
  due?: string;
}

interface Store {
  level: Level;
  todos: Todo[];
  byId: Record<string, Todo>;
  next: number | null;
  extra?: unknown;
}

type Shape = { kind: "circle"; r: number } | { kind: "box"; w: number; h: number };

interface Page<T> {
  items: T[];
  first?: T;
}

// Types that hold themselves (issue #154): a field in a `Box`, a struct around
// an alias.
interface Tree {
  value: number;
  left: Tree | null;
  right?: Tree;
}

type Nest = Nest[];

interface Wood {
  tree: Tree;
  nest: Nest;
}

// Types JSON cannot give: no Deserialize for them and what holds them.
class Cart {
  items: Todo[] = [];
}

interface Order {
  cart: Cart;
}

interface Dated {
  at: Date;
}

const TODOS = '[{"id":1,"title":"a","done":false,"due":"x"}]';
const STORE = '{"level":"low","todos":[],"byId":{"2":{"id":2,"title":"b","done":true}},"next":null}';

function cast(text: string): Todo[] {
  return JSON.parse(text) as Todo[]; // read
}

function returned(text: string): Todo[] {
  return JSON.parse(text); // read
}

function isTodo(x: unknown): x is Todo { // read
  return typeof x === "object" && x !== null && "id" in x;
}

function count(todos: Todo[]): number {
  return todos.length;
}

function open(text: string): number {
  const { todos }: Store = JSON.parse(text); // read
  return todos.length;
}

function load<T>(text: string): T {
  return JSON.parse(text) as T; // read, whole: any type
}

function titles(text: string): string[] {
  const raw = JSON.parse(text); // no type
  const same = structuredClone(raw); // no read: a generic function takes anything
  const first: Todo = { id: raw[0].id, title: raw[0].title, done: same[0].done }; // no read: the program makes the object
  return raw.map((r: Todo) => r.title).concat(first.title); // read
}

const store: Store = JSON.parse(STORE); // read
const shape = JSON.parse('{"kind":"box","w":2,"h":3}') as Shape; // read, whole: printed below
const page = JSON.parse(`{"items":${TODOS}}`) as Page<Todo>; // read
const inline = JSON.parse('{"a":1}') as { a: number; b?: Level }; // read, whole: its keys are listed
const wood = JSON.parse('{"tree":{"value":1,"left":null},"nest":[[]]}') as Wood; // read
const words = JSON.parse('["x","y"]') as string[]; // no read: it holds no object
const table = JSON.parse('{"a":[1,null]}') as Record<string, (number | null)[]>; // no read
const cart = JSON.parse('{"items":[]}') as Cart; // read: the rules drop it, a class
const order = JSON.parse('{"cart":{"items":[]}}') as Order; // read: the rules drop it
const dated = JSON.parse('{"at":"2026-01-02"}') as Dated; // read: the rules drop it
const loose: unknown = JSON.parse(TODOS); // no read
const pair = [1, 2] as const; // no read

console.log(cast(TODOS).length, returned(TODOS)[0].title, isTodo(loose), titles(TODOS).join());
console.log(count(JSON.parse(TODOS)), load<Todo[]>(TODOS)[0].id); // read
console.log(store.byId["2"].title, open(STORE), shape.kind, page.items.length, inline.a, words.join(), table.a.length);
console.log(JSON.stringify(shape), Object.keys(inline).length, wood.tree.value, wood.nest.length);
console.log(cart.items.length, order.cart.items.length, String(dated.at), pair.length);
