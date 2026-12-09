// Issue #47: fs write functions a project module passes on under other
// names. Calls of them are recorded where they are imported (modes.ts).
import * as fs from "node:fs";
import { appendFileSync } from "node:fs";

export { writeFileSync as save } from "node:fs";
export { appendFileSync as add };
export const makeDir = fs.mkdirSync;
