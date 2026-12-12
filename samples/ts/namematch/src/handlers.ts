// The routes: request parsing and responses around the matching core.
import { matchAll, rank, summarize } from "./matchcore.ts";
import type { Match } from "./matchcore.ts";
import { HttpError, json, Request, Router } from "./minihttp.ts";
import type { Response } from "./minihttp.ts";

function limitOf(req: Request): number {
  const raw = req.query.get("limit") ?? "5";
  const limit = Number(raw);
  if (Number.isNaN(limit)) throw new HttpError(400, `limit is not a number: ${raw}`);
  return limit;
}

function catalogOf(req: Request): string[] {
  const at = req.lines.indexOf("--");
  if (at < 0) throw new HttpError(400, "the body needs a catalog, a `--` line and the queries");
  return req.lines.slice(0, at);
}

function shown(matches: Match[]): object[] {
  return matches.map((m) => ({ name: m.name, score: Number(m.score.toFixed(4)), distance: m.distance }));
}

export function routes(): Router {
  const router = new Router();
  router.post("/match", (req) => {
    const catalog = catalogOf(req);
    const query = req.query.get("q") ?? "";
    return json(200, { query, matches: shown(rank(catalog, query, limitOf(req))) });
  });
  router.post("/batch", (req) => {
    const catalog = catalogOf(req);
    const queries = req.lines.slice(req.lines.indexOf("--") + 1);
    const threshold = Number(req.query.get("threshold") ?? "0.5");
    const results = matchAll(catalog, queries, limitOf(req));
    const summary = summarize(results, threshold);
    const body: Record<string, unknown> = {};
    for (const [query, matches] of results) body[query] = shown(matches);
    return json(200, {
      results: body,
      summary: {
        queries: summary.queries,
        matched: summary.matched,
        best: summary.best === null ? null : shown([summary.best])[0],
        note: summary.note ?? null,
      },
    });
  });
  return router;
}
