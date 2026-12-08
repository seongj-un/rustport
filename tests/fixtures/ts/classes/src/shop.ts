// Classes: fields with and without initializers, private members, static
// members, and methods that change `this` directly or through calls.

import { NotFound } from "./errors.ts";

export class Item {
  readonly name: string;
  price: number;

  constructor(name: string, price: number) {
    this.name = name;
    this.price = price;
  }

  applyDiscount(rate: number): void {
    this.price = this.price * (1 - rate);
  }
}

export class Shop {
  static readonly CURRENCY = "KRW";
  #items = new Map<string, Item>();
  private log: string[] = [];
  count = 0;

  add(item: Item): void {
    this.#items.set(item.name, item);
    this.#note("add");
  }

  #note(what: string): void {
    this.log.push(what);
  }

  get(name: string): Item {
    const item = this.#items.get(name);
    if (item === undefined) throw new NotFound(name);
    return item;
  }

  discount(name: string, rate: number): void {
    this.get(name).applyDiscount(rate);
  }

  total(): number {
    let sum = 0;
    for (const item of this.#items.values()) sum += item.price;
    return sum;
  }

  static empty(): Shop {
    return new Shop();
  }
}
