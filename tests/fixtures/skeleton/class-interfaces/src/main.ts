import { type Events, Kept, Once, tell } from "./events.ts";
import { Logger, both, fill, open, report } from "./logger.ts";
import { Failure, Item, Refused } from "./props.ts";
import { Circle, largest, shapes } from "./shapes.ts";
import { Memory, type Sink, Strict } from "./sink.ts";

// One object with three names: a change by one is seen by all.
const shared: Sink = new Memory("shared");
const a = new Logger(shared, "a:");
const b = new Logger(shared, "b:");
a.log("one");
b.log("two");
a.tag();
console.log(report(shared), shared.lines.length);
console.log(both(shared, a), report(shared));
console.log(shared.flush(), report(shared));

// Lent, not handed over: the class's own name goes on.
const strict = new Strict();
fill(strict, 2);
console.log(report(strict), strict.flush());
try {
  fill(strict, 1);
} catch (e) {
  console.log(e instanceof Error ? e.message : "?");
}

function local(): string {
  const mine = new Memory("mine");
  mine.write("first");
  const logger = new Logger(mine, "c:");
  logger.log("second");
  const other = open(null, (name) => new Memory(name));
  logger.move(other);
  logger.log("third");
  return `${report(other)} ${logger.tag()}`;
}
console.log(local());

console.log(largest(shapes)?.name(), shapes.map((s) => `${s.kind}${s.area()}/${s.corners.length}`).join(" "));
console.log(largest([new Circle(2)])?.area(), largest([]) === null);

const item = new Item(3, undefined, undefined, 1);
console.log(item.describe(), JSON.stringify(item), Object.keys(new Item(4, "x", "n")).join(","));
const failure = new Failure(7, "bad");
console.log(failure.code, failure.message);
const refused = new Refused("no");
console.log(refused.message, refused.retry, refused.name);

// Computed once: every reading gives the same objects.
const named: Record<string, Sink> = { x: new Memory("x"), y: new Memory("y") };
function pick(name: string): Sink {
  return named[name]!;
}
pick("x").write("1");
pick("x").write("2");
for (const [key, sink] of Object.entries(named)) console.log(key, sink.lines.join("|"));

// A function kept behind an interface writes to the object the program has.
const told: Sink = new Memory("told");
for (const events of [new Kept(), new Once()] as Events[]) {
  tell(events, told);
  events.fire(3);
}
console.log(told.lines.join("|"));
