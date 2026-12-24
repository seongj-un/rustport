/** Nothing changes a shape: no `RefCell`. */
export interface Shape {
  readonly kind: string;
  readonly corners: number[];
  area(): number;
  name(): string;
}

export class Circle implements Shape {
  readonly kind = "circle";
  readonly corners: number[] = [];

  constructor(readonly r: number) {}

  area(): number {
    return 3 * this.r * this.r;
  }

  name(): string {
    return this.kind;
  }
}

export class Square implements Shape {
  readonly kind: string = "square";

  constructor(private side: number, readonly corners: number[] = [1, 2, 3, 4]) {}

  area(): number {
    return this.side ** 2;
  }

  name(): string {
    return `${this.kind} ${this.side}`;
  }
}

export const shapes: Shape[] = [new Circle(1), new Square(2)];

export function largest(all: Shape[]): Shape | null {
  let best: Shape | null = null;
  for (const shape of all) if (best === null || shape.area() > best.area()) best = shape;
  return best;
}
