// Imports a generic function from another module: the skeleton's import
// must resolve before the model has written it (`--skeleton-only`).

import process from "node:process";
import { firstOf, twice } from "./util.ts";

console.log(firstOf(process.argv.slice(2)) ?? "none", twice(2));
