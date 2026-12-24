/** `name` as a field, its own and inherited. */
export class NotFound extends Error {
  name = "NotFound";
}

export class Gone extends NotFound {}

export class Plain extends Error {}

export class Coded extends Error {
  override readonly name = "Coded";
  code = 7;
}
