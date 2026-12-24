export const Color = { Red: "red", Green: "green" } as const;
export type Color = (typeof Color)[keyof typeof Color];

export interface Point { x: number; y: number }
export function Point(x: number, y: number): Point {
  return { x, y };
}
export function flip(c: Color): Color {
  return c === Color.Red ? Color.Green : Color.Red;
}

export class Head {
  "content-type" = "text/plain";
}
