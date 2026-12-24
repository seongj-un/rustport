// Type parameters no field uses: rustc refuses such a struct or enum
// (E0392) and such an alias (E0091). The struct gets a `PhantomData`.

interface Event<T> {
  name: string;
  size: number;
}

class Parser<T> {
  private count = 0;

  parse(text: string): string {
    this.count += 1;
    return `${this.count}:${text.trim()}`;
  }

  first(values: T[]): number {
    return values.length;
  }
}

interface Chain<T> {
  label: string;
  next: Chain<T> | null;
}

type Outcome<T, E> = { kind: "ok"; value: T } | { kind: "bad"; message: string };

type Id<T> = string;

class Stack<T> {
  items: T[] = [];
}

function describe(event: Event<number>): string {
  return `${event.name}/${event.size}`;
}

const event: Event<number> = { name: "open", size: 2 };
const parser = new Parser<string>();
const chain: Chain<number> = { label: "a", next: { label: "b", next: null } };
const outcome: Outcome<number, Error> = { kind: "ok", value: 3 };
const id: Id<Event<number>> = "e-1";
const stack = new Stack<number>();
stack.items.push(4);
console.log(describe(event), parser.parse(" x "), parser.first(["y"]), chain.next?.label);
console.log(JSON.stringify(event), JSON.stringify(outcome), id, stack.items.length);
