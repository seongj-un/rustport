// The value `Color` is not imported: this module has its own `color`.
import type { Color } from "./color.ts";
import type { Color as Tint } from "./color.ts";

const color = new Map<Color, string>([["red", "빨강"], ["green", "초록"]]);

export function label(c: Tint): string {
  return color.get(c) ?? c;
}
