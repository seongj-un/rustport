// A module named `process` and a field named `process`: the safety checks
// read a bare `process` as `std::process`, so both get other Rust names.

export interface Job {
  name: string;
  process: string;
}

export function runAll(jobs: Job[]): string[] {
  return jobs.map((j) => `${j.name}:${j.process}`);
}
