// A generic class: its impl needs the type parameter too.

import process from "node:process";

class Stack<T> {
  private items: T[] = [];

  push(item: T): void {
    this.items.push(item);
  }

  pop(): T | undefined {
    return this.items.pop();
  }

  size(): number {
    return this.items.length;
  }
}

const stack = new Stack<string>();
for (const a of process.argv.slice(2)) stack.push(a);
console.log(stack.pop(), stack.size());
