import type { Sink } from "./sink.ts";

/** Its method takes a function: `Kept` keeps it, `Once` only calls it. */
export interface Events {
  on(run: (n: number) => void): void;
  fire(n: number): void;
}

export class Kept implements Events {
  private runs: ((n: number) => void)[] = [];

  on(run: (n: number) => void): void {
    this.runs.push(run);
  }

  fire(n: number): void {
    for (const run of this.runs) run(n);
  }
}

export class Once implements Events {
  private last = 0;

  on(run: (n: number) => void): void {
    run(this.last);
  }

  fire(n: number): void {
    this.last = n;
  }
}

/** Gives the function on, one that uses an object by its interface. */
export function tell(events: Events, sink: Sink): void {
  events.on((n) => sink.write(`n=${n}`));
}
