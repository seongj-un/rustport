// Types that hold themselves: a search tree, a linked list, a generic list,
// a union, two types that hold each other, an error with a cause, a class with
// a callback, and aliases of themselves.

interface Tree {
  value: number;
  left: Tree | null;
  right: Tree | null;
}

function insert(tree: Tree | null, value: number): Tree {
  if (tree === null) return { value, left: null, right: null };
  if (value < tree.value) tree.left = insert(tree.left, value);
  else if (value > tree.value) tree.right = insert(tree.right, value);
  return tree;
}

function walk(tree: Tree | null, out: number[]): void {
  if (tree === null) return;
  walk(tree.left, out);
  out.push(tree.value);
  walk(tree.right, out);
}

function smallest(tree: Tree): number {
  let at = tree;
  while (at.left !== null) at = at.left;
  return at.value;
}

function remove(tree: Tree | null, value: number): Tree | null {
  if (tree === null) return null;
  if (value < tree.value) {
    tree.left = remove(tree.left, value);
    return tree;
  }
  if (value > tree.value) {
    tree.right = remove(tree.right, value);
    return tree;
  }
  if (tree.left === null) return tree.right;
  if (tree.right === null) return tree.left;
  tree.value = smallest(tree.right);
  tree.right = remove(tree.right, tree.value);
  return tree;
}

class ListNode {
  value: string;
  next: ListNode | null = null;

  constructor(value: string) {
    this.value = value;
  }
}

class LinkedList {
  head: ListNode | null = null;
  size = 0;

  append(value: string): void {
    const node = new ListNode(value);
    this.size += 1;
    if (this.head === null) {
      this.head = node;
      return;
    }
    let at = this.head;
    while (at.next !== null) at = at.next;
    at.next = node;
  }

  reverse(): void {
    let done: ListNode | null = null;
    let at = this.head;
    while (at !== null) {
      const next: ListNode | null = at.next;
      at.next = done;
      done = at;
      at = next;
    }
    this.head = done;
  }

  remove(value: string): boolean {
    let before: ListNode | null = null;
    let at = this.head;
    while (at !== null) {
      if (at.value === value) {
        if (before === null) this.head = at.next;
        else before.next = at.next;
        this.size -= 1;
        return true;
      }
      before = at;
      at = at.next;
    }
    return false;
  }

  values(): string[] {
    const out: string[] = [];
    for (let at = this.head; at !== null; at = at.next) out.push(at.value);
    return out;
  }
}

interface Link<T> {
  value: T;
  next: Link<T> | null;
}

function total(link: Link<number> | null): number {
  return link === null ? 0 : link.value + total(link.next);
}

type Expr =
  | { kind: "num"; value: number }
  | { kind: "neg"; inner: Expr }
  | { kind: "add"; left: Expr; right: Expr };

function evaluate(expr: Expr): number {
  switch (expr.kind) {
    case "num":
      return expr.value;
    case "neg":
      return -evaluate(expr.inner);
    case "add":
      return evaluate(expr.left) + evaluate(expr.right);
  }
}

interface Step {
  name: string;
  body: Block | null;
}

interface Block {
  first: Step;
  rest: [Block, number] | null;
}

function names(block: Block): string[] {
  const out = [block.first.name];
  if (block.first.body !== null) out.push(...names(block.first.body));
  if (block.rest !== null) out.push(...names(block.rest[0]));
  return out;
}

class Failure extends Error {
  cause: Failure | null;

  constructor(message: string, cause: Failure | null) {
    super(message);
    this.name = "Failure";
    this.cause = cause;
  }
}

function describe(failure: Failure): string {
  return failure.cause === null ? failure.message : `${failure.message} <- ${describe(failure.cause)}`;
}

class Task {
  run: (n: number) => number;
  next: Task | null = null;

  constructor(run: (n: number) => number) {
    this.run = run;
  }
}

type Nest = Nest[];

function depth(nest: Nest): number {
  let most = 0;
  for (const inner of nest) most = Math.max(most, depth(inner));
  return most + 1;
}

type Folder = Map<string, Entry>;
type Entry = [number, Folder | null];

function weight(folder: Folder): number {
  let sum = 0;
  for (const [own, inner] of folder.values()) sum += own + (inner === null ? 0 : weight(inner));
  return sum;
}

function main(): void {
  let tree: Tree | null = null;
  for (const value of [50, 30, 70, 20, 40, 60, 80, 30]) tree = insert(tree, value);
  const sorted: number[] = [];
  walk(tree, sorted);
  console.log(sorted.join(" "));
  for (const value of [20, 50, 99]) tree = remove(tree, value);
  console.log(JSON.stringify(tree));

  const list = new LinkedList();
  for (const word of ["a", "b", "c", "d"]) list.append(word);
  list.reverse();
  console.log(list.remove("c"), list.remove("z"), list.values().join(","), JSON.stringify(list));
  console.log(total({ value: 1, next: { value: 2, next: null } }));
  const sum: Expr = {
    kind: "add",
    left: { kind: "num", value: 5 },
    right: { kind: "neg", inner: { kind: "num", value: 2 } },
  };
  console.log(evaluate(sum), JSON.stringify(sum));
  const leaf: Block = { first: { name: "leaf", body: null }, rest: null };
  console.log(names({ first: { name: "top", body: leaf }, rest: [leaf, 1] }).join(">"));
  console.log(describe(new Failure("outer", new Failure("inner", null))));
  console.log(new Task((n) => n + 1).run(1));
  const nest: Nest = [[], [[]]];
  console.log(depth(nest), JSON.stringify(nest));
  console.log(weight(new Map([["a", [1, new Map([["b", [2, null]]])]]])));
}

main();
