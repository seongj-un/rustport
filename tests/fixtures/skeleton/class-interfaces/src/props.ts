/** Parameter properties beside a declared field: JSON.stringify and
 * Object.keys print them first. */
export class Item {
  count = 1;
  twice: number;

  constructor(public readonly id: number, protected label = "none", public note?: string, plain = 0, private tags: string[] = []) {
    this.twice = plain;
    // The field keeps what was given.
    id = id * 2;
    this.twice += id;
  }

  describe(): string {
    return `${this.id} ${this.label} ${this.note ?? "-"} ${this.twice} ${this.tags.length}`;
  }
}

/** Declares the error's own message once more: one field all the same. */
export class Refused extends Error {
  constructor(public message: string, readonly retry = false) {
    super(message);
  }
}

export class Failure extends Error {
  constructor(public code: number, message: string) {
    super(message);
  }
}
