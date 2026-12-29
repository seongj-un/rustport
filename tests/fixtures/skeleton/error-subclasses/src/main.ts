import { AppError, Checked, HttpError, Kinded, Named, Parsed } from "./errors.ts";

class Missing extends AppError {}
/** The field again with another value: one field, in the place it has above. */
class Late extends Missing {
  code = 7;
  days = 3;
}
class NotFound extends HttpError {}
class NoPage extends NotFound {
  readonly reason = "no page";
}
/** Its own constructor calls the one above. */
class Gone extends HttpError {
  constructor(what: string) {
    super(`${what} is gone`, 410, what);
  }
}
class Renamed extends Named {}
class Typed extends Kinded {}
class Below extends Checked {}
class BadToken extends Parsed {}

function make(kind: string): Error {
  switch (kind) {
    case "missing":
      return new Missing("nothing here");
    case "late":
      return new Late("too late");
    case "none":
      return new NotFound("not there", 404);
    case "page":
      return new NoPage("no such page", 404, "/admin");
    case "gone":
      return new Gone("page");
    case "renamed":
      return new Renamed("a name");
    case "typed":
      return new Typed("a kind");
    case "token":
      return new BadToken("bad token", { line: 2, column: 5 });
    case "below":
      return new Below(5);
    default:
      return new Below(-1);
  }
}

function show(kind: string): string {
  try {
    throw make(kind);
  } catch (e) {
    if (e instanceof Late) return `${e.name} ${e.code} ${e.hint} ${e.days} ${e.message}`;
    if (e instanceof AppError) return `${e.name} ${e.code} ${e.hint} ${e.message}`;
    if (e instanceof NoPage) return `${e.name} ${e.status} ${e.path} ${e.tags.length} ${e.reason}`;
    if (e instanceof HttpError) return `${e.name} ${e.status} ${e.path ?? "-"} ${e.tags.length} ${e.message}`;
    if (e instanceof Kinded) return `${e.name} ${e.kind} ${e.message}`;
    if (e instanceof Parsed) return `${e.name} ${e.at.line}:${e.at.column} ${e.message}`;
    if (e instanceof Checked) return `${e.name} ${e.limit} ${e.message}`;
    return `${(e as Error).name} ${(e as Error).message}`;
  }
}

for (const kind of ["missing", "late", "none", "page", "gone", "renamed", "typed", "token", "below", "bad"]) {
  console.log(show(kind));
}
