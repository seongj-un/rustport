// Imports the class and the interface the rules cannot declare.

import { Checker } from "./checker.ts";
import type { Holder } from "./checker.ts";

function label(holder: Holder): string {
  return holder.label;
}

const checker = new Checker();
console.log(checker.add(1), checker.add(1), label({ checker, label: "x" }));
