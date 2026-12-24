import { Id } from "./id.ts";

/** Getters, setters and methods that return `this`. */
export class Shelf {
  private _items: number[] = [];
  #reads = 0;
  static #open = 0;
  static last?: string;
  readonly id = new Id();

  constructor() {
    Shelf.#open += 1;
    Shelf.last = this.id.value;
  }

  static get open(): number {
    return Shelf.#open;
  }

  get size(): number {
    return this._items.length;
  }

  /** Counts: reading it changes the shelf. */
  get first(): number {
    this.#reads += 1;
    if (this._items.length === 0) throw new Error("empty shelf");
    return this._items[0];
  }

  set first(v: number) {
    this._items[0] = v;
  }

  get reads(): number {
    return this.#reads;
  }

  set limit(n: number) {
    this._items = this._items.slice(0, n);
  }

  /** The name the setter would have. */
  setLimit(n: number): this {
    this.limit = n;
    return this;
  }

  add(v: number): this {
    this._items.push(v);
    return this;
  }

  say(text: string): this {
    console.log(text, this.size);
    return this;
  }

  take(n: number) {
    if (n > this.size) throw new Error("too many");
    this._items.splice(0, n);
    return this;
  }

  copy(): Shelf {
    const out = new Shelf();
    for (const v of this._items) out.add(v);
    return out;
  }
}

/** Of a type parameter. */
export class Pile<T> {
  items: T[] = [];

  put(v: T): this {
    this.items.push(v);
    return this;
  }
}

/** Reads a getter that changes nothing. */
export function sizeOf(shelf: Shelf): number {
  const { size } = shelf;
  return size;
}

/** Reads a getter that counts and may throw. */
export function firstOf(shelf: Shelf): number {
  return shelf.first;
}

export function double(shelf: Shelf): void {
  shelf.first *= 2;
}

export function chain(shelf: Shelf): void {
  shelf.say("chain").add(9);
}
