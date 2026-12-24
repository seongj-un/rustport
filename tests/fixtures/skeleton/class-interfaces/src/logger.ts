import type { Sink } from "./sink.ts";

/** Keeps the sink it is given. */
export class Logger {
  private count = 0;

  constructor(private sink: Sink, public prefix: string) {}

  log(text: string): void {
    this.count += 1;
    this.sink.write(`${this.prefix}${text}`);
  }

  /** Changes the sink's own array through the interface. */
  tag(): number {
    this.sink.lines.push(`-- ${this.prefix}${this.count}`);
    return this.count;
  }

  move(to: Sink): void {
    this.sink = to;
  }
}

/** The logger may write to the same sink. */
export function both(sink: Sink, logger: Logger): number {
  sink.write("direct");
  logger.log("by the logger");
  return sink.lines.length;
}

/** Reads a sink and is done with it. */
export function report(sink: Sink): string {
  return `${sink.name}: ${sink.lines.join("|")}`;
}

/** Writes to a sink and is done with it. */
export function fill(sink: Sink, n: number): void {
  for (let i = 0; i < n; i++) sink.write(String(i), i);
}

/** Gives a new object as the interface. */
export function open(name: string | null, make: (name: string) => Sink): Sink {
  return make(name ?? "none");
}
