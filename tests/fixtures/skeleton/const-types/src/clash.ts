// TypeScript has `Color` and `color`, `Point` and `point` side by side.
import { Color, Point } from "./color.ts";

const color = new Map<Color, number>([[Color.Red, 1]]);

export function point(p: Point): string {
  const turned = Point(p.y, p.x);
  return `${turned.x},${turned.y},${color.get(Color.Red) ?? 0}`;
}
