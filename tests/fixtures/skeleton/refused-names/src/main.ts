import { include, type Config, type Part } from "./include.ts";

class Rules {
  unsafe = 0;

  include(macro: Part): string {
    this.unsafe += 1;
    return `${macro.macro}:${macro.include}:${this.unsafe}`;
  }
}

const start: Config = { include: ["a"], unsafe: false, extern: 1, type: "t", Type: "T", type2: "t2" };
const rules = new Rules();
console.log(JSON.stringify(include(start, "b")));
console.log(rules.include({ macro: "file", include: "x" }));
console.log(rules.include({ macro: "text", include: "y", size: 1 }));
