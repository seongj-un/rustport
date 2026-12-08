// Types the skeleton has to map: literal unions, discriminated unions,
// optional and nullable fields, collections, function types, generics.

export type Color = "red" | "green" | "blue";
export type Flag = true | false;
type Point = { x: number; y: number };

export type Shape =
  | { kind: "circle"; center: Point; radius: number }
  | { kind: "rect"; corner: Point; size: [number, number] };

export interface Style {
  color: Color;
  width?: number;
  label: string | null;
  tags: readonly string[];
  extra: Record<string, number>;
}

export type Pair<T> = { first: T; second: T };
export type Mapper<T, U> = (value: T, index: number) => U;
export type Mixed = string | number;
export type Picked = Pick<Style, "label" | "color">;

export const palette = new Map<Color, Style>();
export const seen = new Set<string>();
export const PATTERN = /^[a-z]+$/;
export const LIMIT = -42;
export const GREETING = `hello
world`;

export function area(shape: Shape): number {
  switch (shape.kind) {
    case "circle":
      return Math.PI * shape.radius ** 2;
    case "rect":
      return shape.size[0] * shape.size[1];
  }
}

export const swap = <T>(pair: Pair<T>): Pair<T> => ({ first: pair.second, second: pair.first });

export function* countUp(limit: number): Generator<number> {
  for (let i = 0; i < limit; i++) yield i;
}

export function describe(style: Style, scale = 1, ...notes: string[]): string {
  const width = (style.width ?? 1) * scale;
  return [style.color, String(width), style.label ?? "-", ...notes].join(" ");
}

export const lengthOf = ({ first, second }: Pair<string>): number => first.length + second.length;

export function mapAll<T, U>(values: T[], f: Mapper<T, U>): U[] {
  return values.map(f);
}
