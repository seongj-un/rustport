import { type Job, runAll } from "./process.ts";

const jobs: Job[] = [{ name: "a", process: "build" }];
console.log(runAll(jobs).join("\n"), JSON.stringify(jobs[0]));
