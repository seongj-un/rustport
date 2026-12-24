/** Static fields another module reads and a constructor counts up. */
export class Id {
  static next = 1;
  static readonly PREFIX = "id-";
  static readonly made: string[] = [];
  private static last = "";
  static label = (n: number): string => `${Id.PREFIX}${n}`;

  readonly value: string;

  constructor() {
    this.value = Id.label(Id.next++);
    Id.made.push(this.value);
    Id.last = this.value;
  }

  static peek(): string {
    return this.last;
  }
}

export type Kind = "book" | "film";
