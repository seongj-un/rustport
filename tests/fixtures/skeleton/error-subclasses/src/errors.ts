/** A field with a value, and no constructor. */
export class AppError extends Error {
  code = 1;
  hint: string | null = null;
}

/** A constructor and a name of its own. */
export class HttpError extends Error {
  tags: string[] = [];
  constructor(message: string, public readonly status: number, public path?: string) {
    super(message);
    this.name = "HttpError";
  }
}

/** The name of the class that is made. */
export class Named extends Error {
  constructor(message: string) {
    super(message);
    this.name = this.constructor.name;
  }
}

/** A field with that name: another value in each class below. */
export class Kinded extends Error {
  kind: string;
  constructor(message: string) {
    super(message);
    this.kind = this.constructor.name;
  }
}

/** A constructor that throws. */
export class Checked extends Error {
  limit: number;
  constructor(limit: number) {
    super(`over ${limit}`);
    if (limit < 0) throw new AppError("a limit below 0");
    this.limit = limit;
  }
}

/** A field whose type has no name. */
export class Parsed extends Error {
  constructor(message: string, readonly at: { line: number; column: number }) {
    super(message);
  }
}
