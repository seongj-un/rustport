/** What a logger writes to: objects of two classes. */
export interface Sink {
  readonly name: string;
  lines: string[];
  write(line: string, level?: number): void;
  flush: () => number;
}

/** Leaves out the level, and throws nothing. */
export class Memory implements Sink {
  lines: string[] = [];

  constructor(public readonly name: string) {}

  write(line: string): void {
    this.lines.push(line);
  }

  flush(): number {
    const n = this.lines.length;
    this.lines = [];
    return n;
  }
}

/** Fits a `Sink` without saying so: its name is a getter, and it throws
 * when it is full. */
export class Strict {
  lines: string[] = [];
  private seen = 0;

  constructor(private limit = 2) {}

  get name(): string {
    return `strict-${this.limit}`;
  }

  write(line: string, level = 0): void {
    if (this.seen >= this.limit) throw new Error(`full: ${line}`);
    this.seen += 1;
    this.lines.push(level > 0 ? `!${line}` : line);
  }

  flush(): number {
    return this.lines.length;
  }
}
