// Error classes two levels deep.

export class AppError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "AppError";
  }
}

export class NotFound extends AppError {
  readonly key: string;

  constructor(key: string) {
    super(`not found: ${key}`);
    this.key = key;
    this.name = "NotFound";
  }
}
