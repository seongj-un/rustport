// Prints the tag of each value of two unions. The tags `+`, `-` and `*` have
// one variant name in Rust before they are numbered, and so have `a` and `A`.

type Op = "+" | "-" | "*";
type Size = "a" | "A";

interface Add {
  op: "+";
  left: number;
  right: number;
}

interface Sub {
  op: "-";
  left: number;
  right: number;
}

interface Mul {
  op: "*";
  left: number;
  right: number;
}

// In another order than `Op` and `Size` list the tags.
type Expr = Mul | Sub | Add;
type Word = { size: "A"; text: string } | { size: "a"; text: string };

function show(e: Expr): string {
  return `${e.left} ${e.op} ${e.right}`;
}

function spell(w: Word): string {
  return `${w.size} ${w.text}`;
}

console.log(show({ op: "+", left: 1, right: 2 }));
console.log(show({ op: "-", left: 5, right: 3 }));
console.log(show({ op: "*", left: 4, right: 6 }));
console.log(spell({ size: "a", text: "low" }));
console.log(spell({ size: "A", text: "HIGH" }));
