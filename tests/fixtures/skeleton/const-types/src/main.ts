import { Color, Point, flip } from "./color.ts";
import { Color as Paint } from "./color.ts";
import { label } from "./label.ts";
import { point as show } from "./clash.ts";

function letter(c: Color): string {
  return c === Paint.Red ? "R" : "G";
}
function shift(p: Point, dx: number): Point {
  return Point(p.x + dx, p.y);
}
function painted(c: Paint): Paint {
  return flip(c);
}

const p = shift(Point(1, 2), 3);
console.log(letter(flip(Color.Red)), p.x, p.y, painted("green"), label("red"), show(p));
