// A small imitation of a web framework (an Express-like router): the
// outer layer a partial conversion leaves in TypeScript.

export interface Response {
  status: number;
  type: string;
  body: string;
}

export class Request {
  readonly method: string;
  readonly path: string;
  readonly query: Map<string, string>;
  readonly lines: string[];

  constructor(method: string, target: string, lines: string[]) {
    this.method = method;
    const at = target.indexOf("?");
    this.path = at < 0 ? target : target.slice(0, at);
    this.query = new Map();
    if (at >= 0) {
      for (const pair of target.slice(at + 1).split("&")) {
        const eq = pair.indexOf("=");
        const key = eq < 0 ? pair : pair.slice(0, eq);
        this.query.set(decodeURIComponent(key), eq < 0 ? "" : decodeURIComponent(pair.slice(eq + 1)));
      }
    }
    this.lines = lines;
  }
}

export type Handler = (req: Request) => Response;

export class HttpError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = "HttpError";
    this.status = status;
  }
}

export class Router {
  private readonly routes = new Map<string, Handler>();
  private served = 0;

  get(path: string, handler: Handler): void {
    this.routes.set(`GET ${path}`, handler);
  }

  post(path: string, handler: Handler): void {
    this.routes.set(`POST ${path}`, handler);
  }

  handle(req: Request): Response {
    this.served += 1;
    const handler = this.routes.get(`${req.method} ${req.path}`);
    if (handler === undefined) return text(404, `no route for ${req.method} ${req.path}`);
    try {
      return handler(req);
    } catch (err) {
      if (err instanceof HttpError) return text(err.status, err.message);
      if (err instanceof RangeError) return text(400, err.message);
      throw err;
    }
  }

  count(): number {
    return this.served;
  }
}

export function json(status: number, value: unknown): Response {
  return { status, type: "application/json", body: JSON.stringify(value, null, 2) };
}

export function text(status: number, body: string): Response {
  return { status, type: "text/plain", body };
}
