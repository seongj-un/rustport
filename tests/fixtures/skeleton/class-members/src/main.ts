import { Coded, Gone, NotFound, Plain } from "./errors.ts";
import { Id, type Kind } from "./id.ts";
import { Pile, Shelf, chain, double, firstOf, sizeOf } from "./shelf.ts";

const shelf = new Shelf().add(3).add(4).add(5);
chain(shelf);
double(shelf);
console.log(firstOf(shelf), sizeOf(shelf), shelf.reads);
shelf.first = 1;
shelf.setLimit(2).add(8);
console.log(JSON.stringify(shelf));

const other = shelf.copy();
const kind: Kind = "book";
console.log(kind, Shelf.open, Shelf.last, other.size, Id.next, Id.PREFIX, Id.made.join(","), Id.peek());
Id.next = 100;
console.log(new Id().value, Id.label(5));

console.log(other.add(7).take(2).size, new Pile<string>().put("a").put("b").items.join(""));

for (const e of [new NotFound("a"), new Gone("b"), new Plain("c"), new Coded("d")]) {
  console.log(e.name, e.message);
}
try {
  firstOf(new Shelf());
} catch (e) {
  console.log(e instanceof Error ? e.message : "?");
}
